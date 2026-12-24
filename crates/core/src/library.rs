//! The projects screen's library: a folder of project files, one file per project, its subfolders
//! the screen's folders. It lists what the open folder holds (sorted and searched), makes, opens,
//! renames, duplicates and deletes projects and folders, takes project files in and hands them
//! out, keeps the New Project sheet's recent sizes, and remembers the project open last so that
//! the app opens it again.
//!
//! The folder also keeps, hidden from the screen, the library's own settings (`.library`), the
//! folders' dates among them: a folder was last changed when something went into it or out of it
//! (made, imported, copied, moved or deleted there), not when a project inside was saved or
//! renamed, and was made when it was made, whatever its directory's times say. Delete
//! takes projects and folders away for good, after the screen's alert. Files are written whole
//! (beside, then moved over) and read leniently: a file that isn't a project shows as damaged,
//! never as an error.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use parking_lot::{Condvar, Mutex};
use serde_json::{Value, json};
use tooncraft_engine::project::{DEFAULT_FPS, DEFAULT_SIZE, MAX_FPS, MAX_SIDE, MIN_FPS, MIN_SIDE, Project};
use tooncraft_engine::projfile::{self, EditState, Summary};
use tooncraft_engine::psdfile::build::Progress;

use crate::{FileError, Thumbnail, changes, held, unix_now_ms, write_whole};

mod damaged;
pub use damaged::{DamagedMenu, DamagedPlace, RestoreOutcome, damaged_notice_seconds, damaged_popover_place};

/// The library's own settings, beside the projects.
const SETTINGS: &str = ".library";
/// Where earlier versions kept deleted projects for a while (emptied now; hidden from the screen).
const DELETED: &str = ".deleted";
/// The file both apps kept their one project in before there was a library.
const FORMER_PROJECT: &str = "current.tsproj";
/// The New Project sheet keeps this many recent sizes.
const RECENT_SIZES: usize = 4;
/// How many renames are remembered for what was asked of an item before them.
const RENAMES_KEPT: usize = 32;
/// The longest anything waits for a rename under way.
const RENAME_WAIT: std::time::Duration = std::time::Duration::from_secs(60);
/// How deep folders are followed when one is duplicated.
const MOST_DEPTH: usize = 16;
/// The name of a new project or folder, and what a copy's name ends in.
pub const UNNAMED: &str = "Unnamed";
const COPY: &str = "Copy";

/// The orders the view popover offers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum SortOrder {
    Name,
    #[default]
    LastModified,
    LastCreated,
    /// Folders first, then projects, each by name.
    Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ViewMode {
    Grid,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ItemKind {
    Project,
    Folder,
    /// A project file that can't be read.
    Damaged,
}

/// One cell of the projects screen.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LibraryItem {
    /// Its path from the library's folder, `/`-separated (it changes when the item is renamed).
    pub id: String,
    pub kind: ItemKind,
    pub name: String,
    /// The line under the name: "1920 x 1080px 24fps", "3 items".
    pub detail: String,
    /// A project's canvas and rate (none for a folder).
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// When last opened (a project) or changed (a folder), and when made, in milliseconds since
    /// 1970 (UTC).
    pub modified: i64,
    pub created: i64,
    /// Bytes on disk.
    pub size: u64,
    pub selected: bool,
    /// Changes whenever its picture does.
    pub version: u64,
}

/// Which of the select mode's bar buttons can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SelectActions {
    pub edit: bool,
    pub rename: bool,
    pub export: bool,
    pub duplicate: bool,
    pub delete: bool,
}

/// Everything the projects screen shows.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LibraryView {
    /// "Projects", or the open folder's name.
    pub title: String,
    pub in_folder: bool,
    pub selecting: bool,
    pub sort: SortOrder,
    pub view: ViewMode,
    pub search: String,
    pub items: Vec<LibraryItem>,
    pub actions: SelectActions,
}

/// The New Project sheet's values.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ProjectConfig {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// The Keyframing workflow (else Traditional).
    pub keyframing: bool,
}

/// What a tap on a cell did.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TapOutcome {
    /// Open the project file at `path` in the editor.
    OpenProject {
        path: String,
    },
    /// The project is open in another window of the app: `told` says so, and nothing opens.
    OpenElsewhere {
        told: String,
    },
    /// The folder is open now.
    OpenedFolder,
    /// In select mode: the cell was checked or unchecked.
    Toggled,
    /// A damaged project's cell: its popover opens (see [`ProjectLibrary::damaged_menu`]).
    DamagedMenu,
    Nothing,
}

/// What a drag over the screen is over.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DropTarget {
    /// A cell: a folder or a project.
    Item { id: String },
    /// The open folder's title (its back button).
    Back,
    /// The ground among the cells.
    Ground,
    /// Off the cells (the header, the search field).
    Nowhere,
}

/// What a drop did.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DropOutcome {
    Nothing,
    /// The dragged items moved into a folder (or the open one).
    Moved,
    /// Dropped onto a project: a new folder holds it and them, its name to be edited at once.
    NewFolder {
        id: String,
    },
}

/// The drag under way, as the screen draws it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DragView {
    /// What is dragged (the cell held first).
    pub ids: Vec<String>,
    /// The folder the drag rests on, and its picture's opacity (it flickers before it opens).
    pub target: Option<String>,
    pub target_alpha: f32,
    /// Seconds until resting there does something by itself (a folder opens, or the open one is
    /// left, or the flicker turns), for the interface to look again then.
    pub due: Option<f64>,
}

/// Resting a drag on a folder this long opens it (on the open folder's title, leaves it); for the
/// last part of that its picture flickers, each phase this long, between this opacity and full.
pub const DRAG_OPEN_SECONDS: f64 = 1.8;
pub const DRAG_FLICKER_SECONDS: f64 = 0.8;
pub const DRAG_FLICKER_PHASE: f64 = 0.15;
pub const DRAG_FLICKER_ALPHA: f32 = 0.5;

/// A drag: what is dragged, what it rests on, since when; what was checked before it (select mode
/// ends while it lasts and comes back with them if it is called off).
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    ids: Vec<String>,
    over: DropTarget,
    since: f64,
    checked: BTreeSet<String>,
}

/// What Delete in the select bar asks first, and the items it is about.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeletePrompt {
    pub title: String,
    pub message: String,
    pub ids: Vec<String>,
}

/// What an import on the projects screen took in.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectImport {
    /// A new project in the open folder.
    Project {
        id: String,
    },
    /// A new project made of a PSD, at the library's top: its file's path to open now (when it was
    /// the only file picked), and a note to tell (none when all went as asked).
    Psd {
        id: String,
        path: Option<String>,
        note: Option<String>,
    },
    /// Brushes, with a note to tell (none when there is nothing to).
    Brushes {
        note: Option<String>,
    },
    Fonts,
    /// A palette, made current.
    Palette,
}

/// The file endings the projects screen's Import takes (and files other apps open with the app or
/// share to it): projects, brushes and brush collections (ours, and other painting apps' brush
/// files), palettes, fonts and PSDs, and projects a download or a share renamed "….zip".
#[uniffi::export]
pub fn projects_import_endings() -> Vec<String> {
    std::iter::once(projfile::EXTENSION)
        .chain(crate::library_import::BRUSH_ENDINGS)
        .chain(["palette", "otf", "ttf", "ttc", "psd", "psb", crate::library_import::PROJECT_RENAMED_ENDING])
        .map(str::to_owned)
        .collect()
}

/// A project file to hand out, and the name to give it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ExportFile {
    pub path: String,
    pub file_name: String,
}

/// The sheet's values when it opens: "Unnamed", 1920 × 1080 at 24 fps, Traditional.
#[uniffi::export]
pub fn default_project_config() -> ProjectConfig {
    ProjectConfig {
        name: UNNAMED.to_owned(),
        width: DEFAULT_SIZE.0,
        height: DEFAULT_SIZE.1,
        fps: DEFAULT_FPS,
        keyframing: false,
    }
}

/// The sheet's fixed presets; the 720p one is for the Keyframing workflow.
#[uniffi::export]
pub fn project_presets() -> Vec<ProjectConfig> {
    let preset =
        |width, height, fps, keyframing| ProjectConfig { name: UNNAMED.to_owned(), width, height, fps, keyframing };
    vec![
        preset(1920, 1080, 24, false),
        preset(3840, 2160, 24, false),
        preset(1280, 720, 60, true),
        preset(2048, 2048, 24, false),
    ]
}

/// `config` within what a project may be: a name (blank is "Unnamed"), sides 1–4096, 1–60 fps.
#[uniffi::export]
pub fn checked_project_config(config: ProjectConfig) -> ProjectConfig {
    let name = config.name.trim();
    ProjectConfig {
        name: if name.is_empty() { UNNAMED.to_owned() } else { name.to_owned() },
        width: config.width.clamp(MIN_SIDE, MAX_SIDE),
        height: config.height.clamp(MIN_SIDE, MAX_SIDE),
        fps: config.fps.clamp(MIN_FPS, MAX_FPS),
        keyframing: config.keyframing,
    }
}

/// A number typed into one of the sheet's fields, kept within `min`..=`max`; `previous` when the
/// text holds no number.
#[uniffi::export]
pub fn number_from_text(text: String, min: u32, max: u32, previous: u32) -> u32 {
    let digits: String = text.chars().filter(char::is_ascii_digit).take(9).collect();
    match digits.parse::<u32>() {
        Ok(v) => v.clamp(min, max.max(min)),
        Err(_) => previous,
    }
}

/// The sheet's FPS slider: the rate at `t` (0..1 along it), and where a rate sits on it.
#[uniffi::export]
pub fn fps_at(t: f32) -> u32 {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    (MIN_FPS as f32 + t * (MAX_FPS - MIN_FPS) as f32).round() as u32
}

#[uniffi::export]
pub fn fps_slider(fps: u32) -> f32 {
    (fps.clamp(MIN_FPS, MAX_FPS) - MIN_FPS) as f32 / (MAX_FPS - MIN_FPS) as f32
}

/// A preset chip's two parts: "1920 x 1080 px" and "24 fps".
#[uniffi::export]
pub fn config_labels(config: ProjectConfig) -> Vec<String> {
    vec![format!("{} x {} px", config.width, config.height), format!("{} fps", config.fps)]
}

/// A folder's line: "1 item", "3 items".
pub(crate) fn folder_detail(count: usize) -> String {
    if count == 1 { "1 item".to_owned() } else { format!("{count} items") }
}

/// The settings the library keeps.
#[derive(Clone, Debug, PartialEq, Default)]
struct Settings {
    sort: SortOrder,
    recent: Vec<ProjectConfig>,
    /// The project open in the editor when the app last closed, from the library's folder.
    last: Option<String>,
    /// The project being opened whose first frame hasn't shown yet: if the app goes away before
    /// it does (the open froze or crashed it), the next run doesn't open it again.
    opening: Option<String>,
    /// When each project was last opened from the screen (milliseconds since 1970), by its id.
    /// Kept to the millisecond while the app runs, in whole seconds between runs (as a project
    /// file keeps its dates).
    opened: BTreeMap<String, i64>,
    /// Where the demo project is (its id) while it is there.
    demo: Option<String>,
    /// The demo was deleted: it isn't put back.
    demo_hidden: bool,
    /// Each folder's dates, by its id.
    folders: BTreeMap<String, FolderDates>,
}

/// A folder's dates (milliseconds since 1970): when something last went into it or out of it, and
/// when it was made (kept in whole seconds between runs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FolderDates {
    modified: i64,
    created: i64,
}

impl Settings {
    fn read(bytes: &[u8]) -> Settings {
        let Ok(v) = serde_json::from_slice::<Value>(bytes) else { return Settings::default() };
        let text = |k: &str| v.get(k).and_then(Value::as_str);
        let sort = match text("sort") {
            Some("name") => SortOrder::Name,
            Some("created") => SortOrder::LastCreated,
            Some("kind") => SortOrder::Kind,
            _ => SortOrder::LastModified,
        };
        let num = |c: &Value, k: &str, d: u32| {
            c.get(k).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(d)
        };
        let recent = v
            .get("recent")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .take(RECENT_SIZES)
                    .map(|c| {
                        checked_project_config(ProjectConfig {
                            name: UNNAMED.to_owned(),
                            width: num(c, "w", DEFAULT_SIZE.0),
                            height: num(c, "h", DEFAULT_SIZE.1),
                            fps: num(c, "fps", DEFAULT_FPS),
                            keyframing: num(c, "workflow", 0) == 1,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let last = text("last").filter(|p| parts(p).is_some()).map(str::to_owned);
        let opening = text("opening").filter(|p| parts(p).is_some()).map(str::to_owned);
        let opened = v
            .get("opened")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter(|(id, _)| parts(id).is_some())
                    .filter_map(|(id, t)| Some((id.clone(), t.as_i64()?.saturating_mul(1000))))
                    .collect()
            })
            .unwrap_or_default();
        let demo = text("demo").filter(|p| parts(p).is_some()).map(str::to_owned);
        let demo_hidden = v.get("demoHidden").and_then(Value::as_bool).unwrap_or(false);
        let folders = v
            .get("folders")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter(|(id, _)| parts(id).is_some())
                    .filter_map(|(id, d)| {
                        let modified = d.get("m").and_then(Value::as_i64)?;
                        let created = d.get("c").and_then(Value::as_i64).map_or(modified, |c| c.saturating_mul(1000));
                        Some((id.clone(), FolderDates { modified, created }))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Settings { sort, recent, last, opening, opened, demo, demo_hidden, folders }
    }

    fn bytes(&self) -> Vec<u8> {
        let sort = match self.sort {
            SortOrder::Name => "name",
            SortOrder::LastModified => "modified",
            SortOrder::LastCreated => "created",
            SortOrder::Kind => "kind",
        };
        let recent: Vec<Value> = self
            .recent
            .iter()
            .map(|c| json!({"w": c.width, "h": c.height, "fps": c.fps, "workflow": u8::from(c.keyframing)}))
            .collect();
        let opened: BTreeMap<&String, i64> = self.opened.iter().map(|(id, t)| (id, t.div_euclid(1000))).collect();
        let folders: BTreeMap<&String, Value> = self
            .folders
            .iter()
            .map(|(id, d)| (id, json!({"m": d.modified, "c": d.created.div_euclid(1000)})))
            .collect();
        let v = json!({
            "v": 1,
            "sort": sort,
            "recent": recent,
            "last": self.last,
            "opening": self.opening,
            "opened": opened,
            "demo": self.demo,
            "demoHidden": self.demo_hidden,
            "folders": folders,
        });
        serde_json::to_vec_pretty(&v).unwrap_or_default()
    }
}

/// An id's names, each a plain file name (nothing that leads out of the library); none if any
/// isn't.
fn parts(id: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = id.split('/').collect();
    let plain = |p: &&str| {
        !p.is_empty()
            && *p != "."
            && *p != ".."
            && !p.starts_with('.')
            && !p.chars().any(|c| c.is_control() || c == '\\' || c == ':')
    };
    (parts.len() <= MOST_DEPTH + 1 && parts.iter().all(plain)).then_some(parts)
}

/// Whether a directory entry's name is one of ours to show: no hidden files, no half-written ones.
fn shown(name: &str) -> bool {
    !name.starts_with('.') && !name.ends_with(".saving")
}

/// Takes `path` (a project file or a folder) away for good.
fn delete_for_good(path: &Path) -> Result<(), FileError> {
    let gone = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    gone.map_err(|e| io(e, path))?;
    crate::save_guard::forget_previous(path);
    Ok(())
}

/// What a project's file is known by as it is now (its facts `meta`): another once it is saved again.
pub(crate) fn revision_of(path: &Path, meta: &std::fs::Metadata) -> String {
    let (at, size) = changes::stamp(path, meta);
    format!("{at}-{size}")
}

fn is_project_file(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case(projfile::EXTENSION))
}

/// Where `id` is once `old` is at `new`: itself, or something in it (none: it stays).
fn followed(id: &str, old: &str, new: &str) -> Option<String> {
    if id == old {
        Some(new.to_owned())
    } else {
        id.strip_prefix(old).and_then(|r| r.strip_prefix('/')).map(|r| format!("{new}/{r}"))
    }
}

fn millis(t: std::io::Result<SystemTime>) -> Option<i64> {
    let d = t.ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    i64::try_from(d.as_millis()).ok()
}

/// A file name's stem for `name`: what a file name can't hold made `_`.
pub(crate) fn safe_stem(name: &str) -> String {
    let file = projfile::file_name(name);
    file.strip_suffix(&format!(".{}", projfile::EXTENSION)).unwrap_or(&file).to_owned()
}

/// A path in `dir` for `stem` (with `ext`, if any) that nothing holds yet, or that is `keep`:
/// `stem`, then `stem 2`, `stem 3` …
pub(crate) fn unused(dir: &Path, stem: &str, ext: Option<&str>, keep: Option<&Path>) -> Option<PathBuf> {
    let name = |n: u32| {
        let s = if n < 2 { stem.to_owned() } else { format!("{stem} {n}") };
        match ext {
            Some(e) => format!("{s}.{e}"),
            None => s,
        }
    };
    (1..10_000)
        .map(|n| dir.join(name(n)))
        .find(|p| keep.is_some_and(|k| k == p || same_file_name(k, p)) || std::fs::symlink_metadata(p).is_err())
}

/// Whether two paths in one folder differ only in case (one file on most systems).
pub(crate) fn same_file_name(a: &Path, b: &Path) -> bool {
    a.parent() == b.parent()
        && a.file_name().map(|n| n.to_string_lossy().to_lowercase())
            == b.file_name().map(|n| n.to_string_lossy().to_lowercase())
}

fn io(e: std::io::Error, at: &Path) -> FileError {
    FileError::Io { reason: format!("{}: {e}", at.display()) }
}

/// A project's summary, read once per version of its file.
struct Cached {
    stamp: (u128, u64),
    /// None: the file isn't a project we can read.
    summary: Option<Arc<Summary>>,
    /// Its picture when the file has none: rendered from the project.
    rendered: Option<Arc<(u32, u32, Vec<u8>)>>,
}

/// One entry of a folder, as listed.
struct Entry {
    id: String,
    path: PathBuf,
    folder: bool,
    meta: std::fs::Metadata,
}

struct Inner {
    root: PathBuf,
    /// The open folder's names, from the library's folder.
    folder: Vec<String>,
    search: String,
    selecting: bool,
    selected: BTreeSet<String>,
    settings: Settings,
    /// Grid or list: grid at every launch, kept while the app runs.
    view: ViewMode,
    cache: HashMap<PathBuf, Cached>,
    drag: Option<Drag>,
    /// The last time given out by [`Inner::stamp`].
    clock: i64,
    /// When each project made while the library is open was made, to the millisecond (its file
    /// keeps whole seconds), by its id.
    made: BTreeMap<String, i64>,
    /// Where the projects' backups are kept (see [`crate::backup`]).
    backups: PathBuf,
    /// Why the project open last time wasn't opened again (see [`ProjectLibrary::reopen`]).
    reopen_notice: Option<String>,
    /// The project being left (see [`ProjectLibrary::leaving`]).
    left: Option<String>,
    /// The items being renamed (their ids still those before), and the names they show already
    /// (see [`ProjectLibrary::show_renamed`]).
    naming: BTreeMap<String, String>,
    /// What was renamed lately, from which id to which: what was asked of the one before finds it.
    went: Vec<(String, String)>,
}

/// The projects in a folder, for the projects screen.
#[derive(uniffi::Object)]
pub struct ProjectLibrary {
    inner: Mutex<Inner>,
    /// A rename is over (see [`ProjectLibrary::after_renames`]).
    renamed: Condvar,
    /// Held by the rename under way: they are done in turn.
    renaming: Mutex<()>,
    /// The Import under way (see [`crate::projects_import`]).
    pub(crate) import: Mutex<Option<Arc<crate::projects_import::Job>>>,
}

impl std::fmt::Debug for ProjectLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectLibrary").finish_non_exhaustive()
    }
}

impl Inner {
    fn path_of(&self, id: &str) -> Option<PathBuf> {
        Some(parts(id)?.iter().fold(self.root.clone(), |p, n| p.join(n)))
    }

    /// The id of what is at `path` in the library.
    fn id_of(&self, path: &Path) -> Option<String> {
        let names: Option<Vec<&str>> = path.strip_prefix(&self.root).ok()?.iter().map(|n| n.to_str()).collect();
        Some(names?.join("/")).filter(|id| parts(id).is_some())
    }

    fn dir(&self) -> PathBuf {
        self.folder.iter().fold(self.root.clone(), |p, n| p.join(n))
    }

    /// Now, in milliseconds since 1970, each time later than the time before: what is made or
    /// opened after something is newer than it, however close together (dates are exact while
    /// the app runs; only files round them to the second).
    fn stamp(&mut self) -> i64 {
        self.clock = unix_now_ms().max(self.clock.saturating_add(1));
        self.clock
    }

    /// The dates of folder `id` (`meta` its directory's): as kept, else its directory's times now,
    /// kept from then on (saved by the caller).
    fn folder_dates(&mut self, id: &str, meta: &std::fs::Metadata) -> FolderDates {
        if let Some(d) = self.settings.folders.get(id) {
            return *d;
        }
        let modified = millis(meta.modified()).unwrap_or(0);
        let created = millis(meta.created()).unwrap_or(modified);
        let d = FolderDates { modified, created };
        self.settings.folders.insert(id.to_owned(), d);
        d
    }

    /// Something went into the folder `dir_id` (its names) or out of it: it was changed now (the
    /// library's top has no date). Saved by the caller.
    fn touch_folder(&mut self, dir_id: &[String]) {
        if dir_id.is_empty() {
            return;
        }
        let id = dir_id.join("/");
        let Some(path) = self.path_of(&id) else { return };
        let Ok(meta) = std::fs::metadata(&path) else { return };
        let mut d = self.folder_dates(&id, &meta);
        d.modified = self.stamp();
        self.settings.folders.insert(id, d);
    }

    /// The folder `id` is in (its names; none at the top).
    fn parent_of(id: &str) -> Vec<String> {
        let mut names: Vec<String> = id.split('/').map(str::to_owned).collect();
        names.pop();
        names
    }

    /// A folder made now at `id`: made and changed now.
    fn folder_made(&mut self, id: &str) {
        let now = self.stamp();
        self.settings.folders.insert(id.to_owned(), FolderDates { modified: now, created: now });
    }

    /// Forgets the dates of the folder `id` and those inside it (gone).
    fn forget_folder(&mut self, id: &str) {
        let inside = format!("{id}/");
        self.settings.folders.retain(|f, _| f != id && !f.starts_with(&inside));
    }

    /// Forgets the dates of folders that are no longer there.
    fn forget_gone_folders(&mut self) {
        let before = self.settings.folders.len();
        let root = self.root.clone();
        self.settings
            .folders
            .retain(|id, _| parts(id).is_some_and(|p| p.iter().fold(root.clone(), |r, n| r.join(n)).is_dir()));
        if self.settings.folders.len() != before {
            self.save_settings();
        }
    }

    fn id_in(&self, dir_id: &[String], name: &str) -> String {
        let mut parts: Vec<&str> = dir_id.iter().map(String::as_str).collect();
        parts.push(name);
        parts.join("/")
    }

    fn save_settings(&self) {
        if let Err(e) = write_whole(&self.root.join(SETTINGS), &self.settings.bytes()) {
            log::warn!("the library's settings weren't saved: {e}");
        }
    }

    /// What the folder `dir` (`dir_id` its names) shows.
    fn entries(&self, dir: &Path, dir_id: &[String]) -> Vec<Entry> {
        let Ok(list) = std::fs::read_dir(dir) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in list.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if !shown(&name) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(entry.path()) else { continue };
            let folder = meta.is_dir();
            if !folder && !(meta.is_file() && is_project_file(&name)) {
                continue;
            }
            out.push(Entry { id: self.id_in(dir_id, &name), path: entry.path(), folder, meta });
        }
        out
    }

    /// The summary of the project file at `path` (as it is on disk now).
    fn summary(&mut self, path: &Path, meta: &std::fs::Metadata) -> Option<Arc<Summary>> {
        let stamp = changes::stamp(path, meta);
        if let Some(c) = self.cache.get(path).filter(|c| c.stamp == stamp) {
            return c.summary.clone();
        }
        // (only the pieces the summary needs read: never a large project whole)
        let summary = projfile::peek_path(path).ok().map(Arc::new);
        self.cache.insert(path.to_path_buf(), Cached { stamp, summary: summary.clone(), rendered: None });
        summary
    }

    fn item(&mut self, e: &Entry) -> LibraryItem {
        let modified = millis(e.meta.modified()).unwrap_or(0);
        let made = millis(e.meta.created()).unwrap_or(modified);
        let mut item = LibraryItem {
            id: e.id.clone(),
            kind: ItemKind::Folder,
            name: String::new(),
            detail: String::new(),
            width: 0,
            height: 0,
            fps: 0,
            modified,
            created: made,
            size: e.meta.len(),
            selected: self.selected.contains(&e.id),
            version: 0,
        };
        let file_name = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if e.folder {
            let inside: Vec<String> = e.id.split('/').map(str::to_owned).collect();
            item.name = file_name;
            item.detail = folder_detail(self.entries(&e.path, &inside).len());
            let dates = self.folder_dates(&e.id, &e.meta);
            (item.modified, item.created) = (dates.modified, dates.created);
            return item;
        }
        let (stamp, size) = changes::stamp(&e.path, &e.meta);
        item.size = size;
        item.version = (stamp as u64) ^ size.rotate_left(32);
        match self.summary(&e.path, &e.meta) {
            Some(s) => {
                item.kind = ItemKind::Project;
                // last opened: from the screen, or as the file says
                let opened = self.settings.opened.get(&e.id).copied().max(s.opened.map(|t| t.saturating_mul(1000)));
                item.modified = opened.unwrap_or(modified);
                item.name = s.name.clone();
                item.detail = format!("{} x {}px {}fps", s.width, s.height, s.fps);
                (item.width, item.height, item.fps) = (s.width, s.height, s.fps);
                // made: as the file says, to the millisecond when made while the library is open
                let exact = |c: i64| self.made.get(&e.id).copied().filter(|m| m.div_euclid(1000) == c);
                item.created = s.created.map_or(made, |c| exact(c).unwrap_or(c.saturating_mul(1000)));
            }
            None => {
                item.kind = ItemKind::Damaged;
                item.name = "Corrupted".to_owned();
                item.detail =
                    Path::new(&file_name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            }
        }
        item
    }

    /// The open folder's items, searched and sorted.
    fn items(&mut self) -> Vec<LibraryItem> {
        let dir = self.dir();
        let folder = self.folder.clone();
        let entries = self.entries(&dir, &folder);
        let known = self.settings.folders.len();
        let mut items: Vec<LibraryItem> = entries.iter().map(|e| self.item(e)).collect();
        // one being renamed shows its new name already
        for item in &mut items {
            if let Some(name) = self.naming.get(&item.id) {
                item.name.clone_from(name);
            }
        }
        // folders seen for the first time keep the dates they were found with
        if self.settings.folders.len() != known {
            self.save_settings();
        }
        // the open folder's names that hold the search, in any case (accents count)
        let search = self.search.trim().to_lowercase();
        if !search.is_empty() {
            items.retain(|i| i.name.to_lowercase().contains(&search));
        }
        sort(&mut items, self.settings.sort);
        // what was checked and is gone (or searched away) is no longer checked
        let ids: BTreeSet<&String> = items.iter().map(|i| &i.id).collect();
        self.selected.retain(|s| ids.contains(s));
        items
    }

    fn selected_items(&mut self) -> Vec<LibraryItem> {
        self.items().into_iter().filter(|i| i.selected).collect()
    }

    fn actions(items: &[LibraryItem]) -> SelectActions {
        let picked: Vec<&LibraryItem> = items.iter().filter(|i| i.selected).collect();
        let n = picked.len();
        let damaged = picked.iter().any(|i| i.kind == ItemKind::Damaged);
        let folder = picked.iter().any(|i| i.kind == ItemKind::Folder);
        SelectActions {
            edit: n == 1 && !folder,
            rename: n == 1 && !damaged,
            export: n == 1 && !folder,
            duplicate: n >= 1 && !damaged,
            delete: n >= 1,
        }
    }

    fn leave_select_mode(&mut self) {
        self.selecting = false;
        self.selected.clear();
    }

    /// What picking project `id` comes to: the project to open in the editor, or that another
    /// window has it open.
    fn picked(&mut self, id: &str) -> TapOutcome {
        if let Some(Err(e)) = self.path_of(id).map(|p| held::free(&p)) {
            return TapOutcome::OpenElsewhere { told: e.to_string() };
        }
        self.opened(id).map_or(TapOutcome::Nothing, |path| TapOutcome::OpenProject { path })
    }

    /// Remembers `id` as the project open in the editor, opened now (first under Last Modified).
    fn opened(&mut self, id: &str) -> Option<String> {
        let now = self.stamp();
        self.opened_at(id, now)
    }

    /// Remembers `id` as the project open in the editor, opened at `now` (milliseconds since 1970).
    fn opened_at(&mut self, id: &str, now: i64) -> Option<String> {
        let path = self.path_of(id)?;
        self.settings.last = Some(id.to_owned());
        self.settings.opening = Some(id.to_owned());
        self.settings.opened.insert(id.to_owned(), now);
        self.save_settings();
        Some(path.to_string_lossy().into_owned())
    }

    /// An id moved from `old` to `new`: what pointed at it (or into it) follows.
    fn moved(&mut self, old: &str, new: &str) {
        let follow = |id: &str| followed(id, old, new);
        let there = |id: &String| follow(id).unwrap_or_else(|| id.clone());
        self.selected = self.selected.iter().map(there).collect();
        if let Some(drag) = &mut self.drag {
            drag.ids = drag.ids.iter().map(there).collect();
            drag.checked = drag.checked.iter().map(there).collect();
        }
        if let Some(open) = follow(&self.folder.join("/")) {
            self.folder = open.split('/').map(str::to_owned).collect();
        }
        self.naming = std::mem::take(&mut self.naming).into_iter().map(|(id, n)| (there(&id), n)).collect();
        let mut changed = false;
        if let Some(last) = self.settings.last.clone()
            && let Some(to) = follow(&last)
        {
            self.settings.last = Some(to);
            changed = true;
        }
        if let Some(demo) = self.settings.demo.clone()
            && let Some(to) = follow(&demo)
        {
            self.settings.demo = Some(to);
            changed = true;
        }
        let moved: Vec<(String, String, i64)> =
            self.settings.opened.iter().filter_map(|(id, t)| follow(id).map(|to| (id.clone(), to, *t))).collect();
        for (from, to, t) in moved {
            self.settings.opened.remove(&from);
            self.settings.opened.insert(to, t);
            changed = true;
        }
        let made: Vec<(String, String, i64)> =
            self.made.iter().filter_map(|(id, t)| follow(id).map(|to| (id.clone(), to, *t))).collect();
        for (from, to, t) in made {
            self.made.remove(&from);
            self.made.insert(to, t);
        }
        // folders keep their dates wherever they go
        let folders: Vec<(String, String, FolderDates)> =
            self.settings.folders.iter().filter_map(|(id, d)| follow(id).map(|to| (id.clone(), to, *d))).collect();
        for (from, to, d) in folders {
            self.settings.folders.remove(&from);
            self.settings.folders.insert(to, d);
            changed = true;
        }
        if changed {
            self.save_settings();
        }
    }

    /// Where item `id` is now: where the renames since took it, when it is no longer there itself.
    fn now_at(&self, id: &str) -> String {
        let mut id = id.to_owned();
        for _ in 0..self.went.len() {
            if self.path_of(&id).is_some_and(|p| p.exists()) {
                break;
            }
            let Some(to) = self.went.iter().rev().find_map(|(old, new)| followed(&id, old, new)) else { break };
            id = to;
        }
        id
    }

    /// Moves the items `ids` into the folder `into` (its names from the library's folder): each
    /// keeps its file name (made its own beside what is there). Skipped: what is there already, a
    /// folder into itself or into what it holds, what isn't there, what another window has open. How
    /// many moved.
    fn move_into(&mut self, ids: &[String], into: &[String]) -> Result<usize, FileError> {
        let dest = into.iter().fold(self.root.clone(), |p, n| p.join(n));
        let mut moved = 0;
        let mut first_error = None;
        for id in ids {
            let Some(path) = self.path_of(id) else { continue };
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            if path.parent() == Some(dest.as_path()) || dest.starts_with(&path) {
                continue;
            }
            let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if let Err(e) = held::all_free(&path) {
                first_error.get_or_insert(e);
                continue;
            }
            let to = if meta.is_dir() {
                unused(&dest, &file, None, None)
            } else {
                let stem = Path::new(&file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                unused(&dest, &stem, Some(projfile::EXTENSION), None)
            };
            let Some(to) = to else { continue };
            match changes::rename(&path, &to) {
                Ok(()) => {
                    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let new_id = self.id_in(into, &name);
                    self.moved(id, &new_id);
                    // the folder it left and the one it went into were changed now
                    self.touch_folder(&Inner::parent_of(id));
                    self.touch_folder(into);
                    self.save_settings();
                    moved += 1;
                }
                Err(e) => {
                    log::error!("moving {id}: {e}");
                    first_error.get_or_insert(io(e, &path));
                }
            }
        }
        match first_error {
            Some(e) if moved == 0 => Err(e),
            _ => Ok(moved),
        }
    }

    /// The opacity of the folder a drag has rested on for `held` seconds.
    fn flicker(held: f64) -> f32 {
        let from = DRAG_OPEN_SECONDS - DRAG_FLICKER_SECONDS;
        if held < from {
            return 1.0;
        }
        if ((held - from) / DRAG_FLICKER_PHASE).floor() as i64 % 2 == 0 { DRAG_FLICKER_ALPHA } else { 1.0 }
    }

    /// The folder `target` is, if a drag may rest on it to open it (shown, not dragged).
    fn openable(&mut self, target: &DropTarget, dragged: &[String]) -> Option<String> {
        let DropTarget::Item { id } = target else { return None };
        if dragged.contains(id) {
            return None;
        }
        let items = self.items();
        items.iter().find(|i| i.id == *id && i.kind == ItemKind::Folder).map(|i| i.id.clone())
    }

    /// The demo project is put in at the top of the library whenever it isn't there, unless it was
    /// deleted. It says it was last opened long ago, so it sorts after what is opened since.
    fn put_in_demo(&mut self) {
        if self.settings.demo_hidden
            || self.settings.demo.as_deref().and_then(|d| self.path_of(d)).is_some_and(|p| p.is_file())
        {
            return;
        }
        let made = projfile::write(&crate::demo::project(), &EditState::default(), crate::demo::OPENED)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                let to = unused(&self.root, &safe_stem(crate::demo::NAME), Some(projfile::EXTENSION), None)
                    .ok_or_else(|| "no free name".to_owned())?;
                write_whole(&to, &bytes).map_err(|e| e.to_string())?;
                Ok(to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            });
        match made {
            Ok(id) => {
                self.settings.demo = Some(id);
                self.save_settings();
            }
            Err(e) => log::warn!("the demo project wasn't put in: {e}"),
        }
    }

    /// The ids of every project in the library (in every folder), as their files say.
    fn project_ids(&mut self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut dirs = vec![(self.root.clone(), Vec::<String>::new())];
        while let Some((dir, names)) = dirs.pop() {
            if names.len() > MOST_DEPTH {
                continue;
            }
            for e in self.entries(&dir, &names) {
                if e.folder {
                    dirs.push((e.path.clone(), e.id.split('/').map(str::to_owned).collect()));
                } else if let Some(s) = self.summary(&e.path, &e.meta) {
                    out.insert(s.id.clone());
                }
            }
        }
        out
    }

    /// Empties the deleted items earlier versions kept for a while.
    fn empty_old_deleted(&self) {
        let bin = self.root.join(DELETED);
        if bin.is_dir()
            && let Err(e) = std::fs::remove_dir_all(&bin)
        {
            log::warn!("the earlier deleted items stay: {}: {e}", bin.display());
        }
    }

    /// The file both apps kept their project in before the library: it becomes a project of the
    /// library, under its own name, and the one the app opens.
    fn take_in_former_project(&mut self) {
        let former = self.root.join(FORMER_PROJECT);
        if !former.is_file() {
            return;
        }
        let name = projfile::peek_path(&former).ok().map(|s| s.name);
        let stem = safe_stem(name.as_deref().unwrap_or(UNNAMED));
        // never over a project of that name already there
        let Some(to) = unused(&self.root, &stem, Some(projfile::EXTENSION), None).filter(|p| *p != former) else {
            return;
        };
        match std::fs::rename(&former, &to) {
            Ok(()) => {
                log::info!("the kept project is now {}", to.display());
                if self.settings.last.is_none() {
                    self.settings.last = to.file_name().map(|n| n.to_string_lossy().into_owned());
                    self.save_settings();
                }
            }
            Err(e) => log::warn!("the kept project stays where it was: {e}"),
        }
    }
}

/// Two names as a file browser orders them: without regard to case, runs of digits by their
/// value ("Shot 2" before "Shot 10").
pub(crate) fn natural_order(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let run = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (m, n) = (run(&mut x), run(&mut y));
                let (m, n) = (m.trim_start_matches('0'), n.trim_start_matches('0'));
                let by = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
                if by != Ordering::Equal {
                    return by;
                }
            }
            (Some(c), Some(d)) => {
                let by = c.to_lowercase().cmp(d.to_lowercase());
                if by != Ordering::Equal {
                    return by;
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Sorts `items` in `order`: damaged files last (by id); otherwise by name, by when last opened
/// (projects) or changed (folders), by when made, or folders first; newest first (to the
/// millisecond), ties by name, then by id.
fn sort(items: &mut [LibraryItem], order: SortOrder) {
    let by_name = |a: &LibraryItem, b: &LibraryItem| {
        if a.name == b.name { a.id.cmp(&b.id) } else { natural_order(&a.name, &b.name).then_with(|| a.id.cmp(&b.id)) }
    };
    items.sort_by(|a, b| {
        let (da, db) = (a.kind == ItemKind::Damaged, b.kind == ItemKind::Damaged);
        if da || db {
            return da.cmp(&db).then_with(|| a.id.cmp(&b.id));
        }
        match order {
            SortOrder::Name => by_name(a, b),
            SortOrder::LastModified => b.modified.cmp(&a.modified).then_with(|| by_name(a, b)),
            SortOrder::LastCreated => b.created.cmp(&a.created).then_with(|| by_name(a, b)),
            SortOrder::Kind => {
                (a.kind != ItemKind::Folder).cmp(&(b.kind != ItemKind::Folder)).then_with(|| by_name(a, b))
            }
        }
    });
}

/// `rgba` (`sw` × `sh`, straight alpha) cut to fill `w` × `h` (scaled to cover it, centred, the
/// overflow cut off), each pixel the average of samples under it; premultiplied.
pub(crate) fn cover(sw: u32, sh: u32, rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0u8; w as usize * h as usize * 4];
    if sw == 0 || sh == 0 || rgba.len() < sw as usize * sh as usize * 4 {
        return out;
    }
    let scale = (w as f32 / sw as f32).max(h as f32 / sh as f32);
    let (ox, oy) = ((sw as f32 - w as f32 / scale) / 2.0, (sh as f32 - h as f32 / scale) / 2.0);
    let n = (1.0 / scale).ceil().clamp(1.0, 6.0) as u32;
    let step = 1.0 / (scale * n as f32);
    for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
        let mut sum = [0.0f32; 4];
        for j in 0..n {
            for k in 0..n {
                let sx = (ox + x / scale + (k as f32 + 0.5) * step).clamp(0.0, sw as f32 - 1.0) as usize;
                let sy = (oy + y / scale + (j as f32 + 0.5) * step).clamp(0.0, sh as f32 - 1.0) as usize;
                let at = (sy * sw as usize + sx) * 4;
                if let Some(&[r, g, b, a]) = rgba.get(at..at + 4).and_then(|s| s.as_array::<4>()) {
                    let a = f32::from(a) / 255.0;
                    sum[0] += f32::from(r) * a;
                    sum[1] += f32::from(g) * a;
                    sum[2] += f32::from(b) * a;
                    sum[3] += a * 255.0;
                }
            }
        }
        let count = (n * n) as f32;
        for (p, s) in px.iter_mut().zip(sum) {
            *p = (s / count).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

#[uniffi::export]
impl ProjectLibrary {
    /// The library in the folder at `root` (made if it isn't there). The project file the apps
    /// kept before there was a library becomes one of its projects; what earlier versions kept of
    /// deleted projects goes for good; the demo project is put in when it isn't there (unless it
    /// was deleted).
    #[uniffi::constructor]
    pub fn new(root: String) -> Arc<ProjectLibrary> {
        let root = PathBuf::from(root);
        if let Err(e) = std::fs::create_dir_all(&root) {
            log::error!("the projects folder {} can't be made: {e}", root.display());
        }
        let settings = std::fs::read(root.join(SETTINGS)).map(|b| Settings::read(&b)).unwrap_or_default();
        let mut inner = Inner {
            root: root.clone(),
            folder: Vec::new(),
            search: String::new(),
            selecting: false,
            selected: BTreeSet::new(),
            settings,
            view: ViewMode::Grid,
            cache: HashMap::new(),
            drag: None,
            clock: 0,
            made: BTreeMap::new(),
            backups: crate::backup::folder_beside(&root),
            reopen_notice: None,
            left: None,
            naming: BTreeMap::new(),
            went: Vec::new(),
        };
        inner.take_in_former_project();
        inner.put_in_demo();
        inner.empty_old_deleted();
        inner.forget_gone_folders();
        Arc::new(ProjectLibrary {
            inner: Mutex::new(inner),
            renamed: Condvar::new(),
            renaming: Mutex::new(()),
            import: Mutex::new(None),
        })
    }

    /// Everything the projects screen shows now.
    pub fn view(&self) -> LibraryView {
        let mut st = self.inner.lock();
        let items = st.items();
        LibraryView {
            title: st.folder.last().cloned().unwrap_or_else(|| "Projects".to_owned()),
            in_folder: !st.folder.is_empty(),
            selecting: st.selecting,
            sort: st.settings.sort,
            view: st.view,
            search: st.search.clone(),
            actions: Inner::actions(&items),
            items,
        }
    }

    /// Item `id`'s picture cut to fill `width` × `height` pixels (premultiplied RGBA); none for a
    /// folder or a damaged file. A project file without a picture gets one drawn from it.
    ///
    /// The library is held only to find what is kept of it: the picture is read, drawn and cut
    /// with it let go of, so that the interface's thread lists, taps and opens meanwhile (the
    /// projects screen makes its pictures on a thread of their own).
    pub fn thumbnail(&self, id: String, width: u32, height: u32) -> Option<Thumbnail> {
        let (w, h) = (width.clamp(1, 2048), height.clamp(1, 2048));
        let (path, summary, rendered) = {
            let mut st = self.inner.lock();
            let path = st.path_of(&id)?;
            let meta = std::fs::metadata(&path).ok().filter(std::fs::Metadata::is_file)?;
            let summary = st.summary(&path, &meta)?;
            let rendered = st.cache.get(&path).and_then(|c| c.rendered.clone());
            (path, summary, rendered)
        };
        #[cfg(test)]
        tests::pause_at(&path);
        let picture = match &summary.thumbnail {
            Some((sw, sh, px)) => cover(*sw, *sh, px, w, h),
            None => {
                let rendered = match rendered {
                    Some(r) => r,
                    None => {
                        let opened = projfile::read_path(&path).ok()?;
                        let r = Arc::new(projfile::thumbnail(&opened.project)?);
                        // kept for next time, unless the file changed meanwhile (a new summary)
                        let mut st = self.inner.lock();
                        if let Some(c) = st
                            .cache
                            .get_mut(&path)
                            .filter(|c| c.summary.as_ref().is_some_and(|s| Arc::ptr_eq(s, &summary)))
                        {
                            c.rendered = Some(Arc::clone(&r));
                        }
                        r
                    }
                };
                cover(rendered.0, rendered.1, &rendered.2, w, h)
            }
        };
        Some(Thumbnail { width: w, height: h, pixels: picture })
    }

    pub fn set_sort(&self, order: SortOrder) {
        let mut st = self.inner.lock();
        if st.settings.sort != order {
            st.settings.sort = order;
            st.save_settings();
        }
    }

    /// Grid or list (not kept: every launch starts with the grid).
    pub fn set_view_mode(&self, mode: ViewMode) {
        self.inner.lock().view = mode;
    }

    pub fn set_search(&self, text: String) {
        self.inner.lock().search = text;
    }

    /// A tap on cell `id`: in select mode it checks or unchecks it; else a folder opens and a
    /// project is to open in the editor.
    pub fn tap(&self, id: String) -> TapOutcome {
        let mut st = self.inner.lock();
        let items = st.items();
        let Some(item) = items.iter().find(|i| i.id == id) else { return TapOutcome::Nothing };
        if st.selecting {
            if !st.selected.remove(&id) {
                st.selected.insert(id);
            }
            return TapOutcome::Toggled;
        }
        match item.kind {
            ItemKind::Folder => {
                st.folder = id.split('/').map(str::to_owned).collect();
                st.search.clear();
                TapOutcome::OpenedFolder
            }
            ItemKind::Project => st.picked(&id),
            ItemKind::Damaged => TapOutcome::DamagedMenu,
        }
    }

    /// A long press on cell `id`: select mode, with it checked.
    pub fn long_press(&self, id: String) {
        let mut st = self.inner.lock();
        if !st.items().iter().any(|i| i.id == id) {
            return;
        }
        if !st.selecting {
            st.selecting = true;
            st.selected.clear();
        }
        st.selected.insert(id);
    }

    /// Select (on) or Done (off, nothing checked).
    pub fn set_selecting(&self, on: bool) {
        let mut st = self.inner.lock();
        if on {
            st.selecting = true;
        } else {
            st.leave_select_mode();
        }
    }

    /// Back out of the open folder; false at the top.
    pub fn back(&self) -> bool {
        let mut st = self.inner.lock();
        if st.folder.pop().is_none() {
            return false;
        }
        st.search.clear();
        st.leave_select_mode();
        true
    }

    /// Edit in the select bar, as a tap on the one checked item: a project to open in the editor,
    /// or a damaged project's popover (select mode staying).
    pub fn edit_selected(&self) -> TapOutcome {
        let mut st = self.inner.lock();
        let picked = st.selected_items();
        let [one] = picked.as_slice() else { return TapOutcome::Nothing };
        match one.kind {
            ItemKind::Project => {
                let id = one.id.clone();
                st.leave_select_mode();
                st.picked(&id)
            }
            ItemKind::Damaged => TapOutcome::DamagedMenu,
            ItemKind::Folder => TapOutcome::Nothing,
        }
    }

    /// The one checked item, for Rename in the select bar.
    pub fn selected_one(&self) -> Option<LibraryItem> {
        let mut st = self.inner.lock();
        let picked = st.selected_items();
        match picked.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        }
    }

    /// Shows item `id` under `name` at once: [`ProjectLibrary::rename`], called next with the same
    /// away from the interface's thread, makes it so (a big project's file takes a while to write
    /// again), or the name it had is back. A blank name changes nothing.
    pub fn show_renamed(&self, id: String, name: String) {
        let name = name.trim();
        if !name.is_empty() {
            let mut st = self.inner.lock();
            // (named while a rename before it ended: by the id it has now, as the rename goes by)
            let id = st.now_at(&id);
            st.naming.insert(id, name.to_owned());
        }
    }

    /// Names project or folder `id` `name` (its file follows); returns its id now. A project keeps
    /// when it was made and last opened. A blank name leaves it as it was. The library is let go of
    /// while a project's file is written; whatever fails, the item is as it was.
    pub fn rename(&self, id: String, name: String) -> Result<String, FileError> {
        let name = name.trim();
        let _in_turn = self.renaming.lock();
        // (renamed again before the rename before it was over)
        let id = self.inner.lock().now_at(&id);
        let renamed = self.rename_item(&id, name);
        let mut st = self.inner.lock();
        let now = renamed.as_ref().unwrap_or(&id).clone();
        if now != id {
            st.moved(&id, &now);
            st.went.push((id, now.clone()));
            let past = st.went.len().saturating_sub(RENAMES_KEPT);
            st.went.drain(..past);
        }
        // its file says its name from here on (unless it is to be renamed again already)
        if st.naming.get(&now).is_some_and(|n| n == name) {
            st.naming.remove(&now);
        }
        drop(st);
        self.renamed.notify_all();
        renamed
    }

    /// The project file at `path` (of the library, or from elsewhere) is to be opened: where it is
    /// once a rename of it under way is over. Waits for that: not to be called on the interface's
    /// thread but to open it there and then.
    pub fn renamed_path(&self, path: String) -> String {
        let Some(id) = self.inner.lock().id_of(Path::new(&path)) else { return path };
        let now = self.after_renames(&id);
        if now == id {
            path
        } else {
            self.inner.lock().path_of(&now).map_or(path, |p| p.to_string_lossy().into_owned())
        }
    }

    /// Waits for every rename under way (the app is about to close).
    pub fn finish_renames(&self) {
        self.after_renames("");
    }

    /// Duplicate in the select bar: a copy of one checked item however many are checked, the first
    /// of them as the screen shows them (a project "… Copy" with an id of its own, made now; a
    /// folder "… Copy" holding copies of what it holds under their own names), beside it. Leaves
    /// select mode.
    pub fn duplicate_selected(&self) -> Result<(), FileError> {
        // what is copied and where, with the library held a moment: the copy is made with it let go of
        let (item, dir, open) = {
            let mut st = self.inner.lock();
            let picked = st.selected_items();
            st.leave_select_mode();
            let Some(item) = picked.into_iter().next() else { return Ok(()) };
            (item, st.dir(), st.folder.clone())
        };
        // (one being renamed is copied under its new name)
        let id = self.after_renames(&item.id);
        let Some(path) = self.inner.lock().path_of(&id) else { return Ok(()) };
        let result = match item.kind {
            ItemKind::Project => self.duplicate_project(&path, &dir).map(|_| ()),
            ItemKind::Folder => {
                let (to, now) = {
                    let mut st = self.inner.lock();
                    (unused(&dir, &safe_stem(&format!("{} {COPY}", item.name)), None, None), st.stamp())
                };
                match to {
                    Some(to) => self.duplicate_folder(&path, &to, 0, now),
                    None => Err(FileError::Io { reason: "no free folder name".into() }),
                }
            }
            ItemKind::Damaged => Ok(()),
        };
        if let Err(e) = &result {
            log::error!("duplicating {}: {e}", item.id);
        }
        // the copy went into the folder open then
        let mut st = self.inner.lock();
        st.touch_folder(&open);
        st.save_settings();
        result
    }

    /// Delete in the select bar: select mode ends at once; what the alert asks (naming the one
    /// item, or the selected projects) and the items it is about. None with nothing checked.
    pub fn delete_prompt(&self) -> Option<DeletePrompt> {
        let mut st = self.inner.lock();
        let picked = st.selected_items();
        st.leave_select_mode();
        let title = match picked.as_slice() {
            [] => return None,
            [one] => format!(
                "Delete \u{201c}{}\u{201d}?",
                if one.kind == ItemKind::Damaged { &one.detail } else { &one.name }
            ),
            _ => "Delete the Selected Projects?".to_owned(),
        };
        let folders = picked.iter().any(|i| i.kind == ItemKind::Folder);
        let message = match (picked.len(), folders) {
            (1, false) => "It will be gone for good. This can't be undone.",
            (1, true) => "It will be gone for good, with everything in it. This can't be undone.",
            (_, false) => "They will be gone for good. This can't be undone.",
            (_, true) => "They will be gone for good, with everything in the folders. This can't be undone.",
        };
        Some(DeletePrompt { title, message: message.to_owned(), ids: picked.iter().map(|i| i.id.clone()).collect() })
    }

    /// The alert's Delete: the items `ids` (and all a folder holds) go for good, but not a project
    /// another window has open (nor a folder it is in). Deleting the demo project keeps it from
    /// coming back.
    pub fn delete_items(&self, ids: Vec<String>) -> Result<(), FileError> {
        let mut first_error = None;
        for id in ids {
            let id = self.after_renames(&id);
            let Some(path) = self.inner.lock().path_of(&id) else { continue };
            if !path.exists() {
                continue;
            }
            // never one another window has open (it stays), nor opened by one meanwhile
            let held = held::all_free(&path).and_then(|()| path.is_file().then(|| held::Hold::take(&path)).transpose());
            let _held = match held {
                Ok(held) => held,
                Err(e) => {
                    first_error.get_or_insert(e);
                    continue;
                }
            };
            // taken away with the library let go of (a folder of big projects takes a while, and
            // the screen lists the projects meanwhile)
            #[cfg(test)]
            tests::pause_at(&path);
            let gone = delete_for_good(&path);
            let mut st = self.inner.lock();
            let within = |l: &str| l == id || l.starts_with(&format!("{id}/"));
            match gone {
                Ok(()) => {
                    if st.settings.last.as_deref().is_some_and(within) {
                        st.settings.last = None;
                    }
                    if st.settings.demo.as_deref().is_some_and(within) {
                        st.settings.demo = None;
                        st.settings.demo_hidden = true;
                    }
                    st.settings.opened.retain(|o, _| !within(o));
                    st.made.retain(|o, _| !within(o));
                    // the folder it was in changed now; a folder's own dates go with it
                    st.forget_folder(&id);
                    st.touch_folder(&Inner::parent_of(&id));
                    st.save_settings();
                }
                Err(e) => {
                    log::error!("deleting {id}: {e}");
                    first_error.get_or_insert(e);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Export in the select bar: the checked projects' files and the names to hand them out
    /// under. Leaves select mode.
    pub fn export_selected(&self) -> Vec<ExportFile> {
        let checked: Vec<String> = self.inner.lock().selected.iter().cloned().collect();
        for id in &checked {
            self.after_renames(id);
        }
        let mut st = self.inner.lock();
        let picked = st.selected_items();
        st.leave_select_mode();
        picked
            .iter()
            .filter(|i| i.kind != ItemKind::Folder)
            .filter_map(|i| {
                let path = st.path_of(&i.id)?;
                let file_name = match i.kind {
                    ItemKind::Damaged => path.file_name()?.to_string_lossy().into_owned(),
                    _ => projfile::file_name(&i.name),
                };
                Some(ExportFile { path: path.to_string_lossy().into_owned(), file_name })
            })
            .collect()
    }

    /// A new folder, "Unnamed", in the open folder; returns its id (to rename it at once).
    pub fn add_folder(&self) -> Result<String, FileError> {
        let mut st = self.inner.lock();
        let dir = st.dir();
        let to =
            unused(&dir, UNNAMED, None, None).ok_or_else(|| FileError::Io { reason: "no free folder name".into() })?;
        std::fs::create_dir_all(&to).map_err(|e| io(e, &to))?;
        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let id = st.id_in(&st.folder, &name);
        st.folder_made(&id);
        let open = st.folder.clone();
        st.touch_folder(&open);
        st.save_settings();
        Ok(id)
    }

    /// Create in the New Project sheet: a new project of `config` in the open folder, kept among
    /// the recent sizes; returns its file's path, to open in the editor.
    pub fn create(&self, config: ProjectConfig) -> Result<String, FileError> {
        let config = checked_project_config(config);
        let mut st = self.inner.lock();
        let project = Project::create(&config.name, config.width, config.height, config.fps);
        // the scene's own as the workflow makes it (the timeline frame by frame either way)
        let own = projfile::SceneView::for_workflow(config.fps, config.keyframing);
        let state = EditState { scene_views: vec![own], ..EditState::default() };
        let now = st.stamp();
        let bytes = projfile::write(&project, &state, now.div_euclid(1000))?;
        let dir = st.dir();
        std::fs::create_dir_all(&dir).map_err(|e| io(e, &dir))?;
        let to = unused(&dir, &safe_stem(&config.name), Some(projfile::EXTENSION), None)
            .ok_or_else(|| FileError::Io { reason: "no free file name".into() })?;
        write_whole(&to, &bytes).map_err(|e| io(e, &to))?;
        let size = ProjectConfig { name: UNNAMED.to_owned(), ..config };
        st.settings.recent.retain(|c| *c != size);
        st.settings.recent.insert(0, size);
        st.settings.recent.truncate(RECENT_SIZES);
        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let id = st.id_in(&st.folder, &name);
        st.made.insert(id.clone(), now);
        st.leave_select_mode();
        let open = st.folder.clone();
        st.touch_folder(&open);
        st.opened_at(&id, now).ok_or_else(|| FileError::Io { reason: format!("no item {id}") })
    }

    /// The sizes used last in the New Project sheet, newest first.
    pub fn recent_configs(&self) -> Vec<ProjectConfig> {
        self.inner.lock().settings.recent.clone()
    }

    /// Import of one of `picked` files: a project file becomes a project in the open folder (its
    /// name as it is; an id the library already has gets one of its own), opened now as far as Last
    /// Modified goes; brushes, brush collections and other apps' brush files go to the brush library, fonts to
    /// the fonts the app keeps; a PSD becomes a new project at the library's top as Settings'
    /// Import › PSD say, opened when it was the only file picked (and opening a PSD from another
    /// app is one file picked). Anything else is refused.
    pub fn import_file(
        &self,
        session: Arc<crate::Session>,
        file_name: String,
        bytes: Vec<u8>,
        picked: u32,
    ) -> Result<ProjectImport, FileError> {
        self.import_told(&session, &file_name, bytes, picked, None)
    }
}

impl ProjectLibrary {
    /// Waits for the renames under way of item `id`, or of what is in it (every one, if `id` is
    /// blank), and says its id after them.
    fn after_renames(&self, id: &str) -> String {
        let mut st = self.inner.lock();
        let until = std::time::Instant::now() + RENAME_WAIT;
        loop {
            // (one renamed again before the rename before it was over waits under the id that gave it)
            let now = st.now_at(id);
            if !st.naming.keys().any(|n| id.is_empty() || followed(n, &now, "").is_some()) {
                return now;
            }
            if self.renamed.wait_until(&mut st, until).timed_out() {
                log::warn!("a rename goes on for long: not waited for");
                return st.now_at(id);
            }
        }
    }

    /// [`ProjectLibrary::rename`]'s work on item `id`: its id under `name`, at which it lies then.
    fn rename_item(&self, id: &str, name: &str) -> Result<String, FileError> {
        let (path, root) = {
            let st = self.inner.lock();
            (st.path_of(id).ok_or_else(|| FileError::Io { reason: format!("no item {id}") })?, st.root.clone())
        };
        let dir = path.parent().map_or(root, Path::to_path_buf);
        let meta = std::fs::metadata(&path).map_err(|e| io(e, &path))?;
        if name.is_empty() {
            return Ok(id.to_owned());
        }
        // never under another window that has it open (it would save the project back under its old
        // name), nor opened by one meanwhile
        held::all_free(&path)?;
        let _held = meta.is_file().then(|| held::Hold::take(&path)).transpose()?;
        let to = if meta.is_dir() {
            if path.file_name().is_some_and(|n| n.to_string_lossy() == name) {
                return Ok(id.to_owned());
            }
            let _st = self.inner.lock();
            let to = unused(&dir, &safe_stem(name), None, Some(&path))
                .ok_or_else(|| FileError::Io { reason: "no free folder name".into() })?;
            std::fs::rename(&path, &to).map_err(|e| io(e, &path))?;
            to
        } else {
            self.rename_project(&path, &dir, name)?
        };
        let file = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(match id.rsplit_once('/') {
            Some((up, _)) => format!("{up}/{file}"),
            None => file,
        })
    }

    /// The project file at `path` in `dir` written again under `name`, with the library let go of, to
    /// a name the screen doesn't list; then, with it held, put in place under its new file name, the
    /// file before it gone. Where it is now.
    fn rename_project(&self, path: &Path, dir: &Path, name: &str) -> Result<PathBuf, FileError> {
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let beside = dir.join(format!(".{file}.renaming"));
        let stamp = |p: &Path| std::fs::metadata(p).ok().map(|m| changes::stamp(p, &m));
        let placed = loop {
            let before = stamp(path);
            #[cfg(test)]
            tests::pause_at(path);
            let left = match self.rewrite(path, &beside, |p| name.clone_into(&mut p.name)) {
                Ok(left) => left,
                Err(e) => break Err(e),
            };
            let _st = self.inner.lock();
            // (saved meanwhile: what it holds now is what is renamed)
            if stamp(path) != before {
                continue;
            }
            let Some(to) = unused(dir, &safe_stem(name), Some(projfile::EXTENSION), Some(path)) else {
                break Err(FileError::Io { reason: "no free file name".into() });
            };
            if let Err(e) = std::fs::rename(&beside, &to) {
                break Err(io(e, &to));
            }
            if to != path && !same_file_name(&to, path) {
                // (the one before can't be taken away: it stays, and the new one goes)
                if let Err(e) = std::fs::remove_file(path) {
                    let _ = std::fs::remove_file(&to);
                    break Err(io(e, path));
                }
                crate::save_guard::move_previous(path, &to);
                changes::move_asides(path, &to);
            }
            // (what changed since the file was written whole is in the new one; not before the old
            // one is gone, which is nothing without it)
            changes::written_anew(path, &to, left);
            break Ok(to);
        };
        if placed.is_err() {
            let _ = std::fs::remove_file(&beside);
        }
        placed
    }

    /// The project at `path` read whole, `change` made to it, written to `to` (beside, then over)
    /// with the dates it had: when it was last opened and made stay as they were (as the file says,
    /// else as its file's times say), so a rename moves it in no order. Whether changes beside it are
    /// left out of it (see [`changes::read_to_write_anew`]).
    fn rewrite(&self, path: &Path, to: &Path, change: impl FnOnce(&mut Project)) -> Result<bool, FileError> {
        let meta = std::fs::metadata(path).map_err(|e| io(e, path))?;
        let said = self.inner.lock().summary(path, &meta);
        let (mut opened, left) = changes::read_to_write_anew(path)?;
        change(&mut opened.project);
        let seconds = |t: std::io::Result<SystemTime>| millis(t).map(|ms| ms.div_euclid(1000));
        let file_time = seconds(meta.modified());
        let last_opened = said.as_ref().and_then(|s| s.opened).or(file_time).unwrap_or(0);
        if opened.project.file.created.is_none() {
            let made = said.as_ref().and_then(|s| s.created).or(seconds(meta.created())).or(file_time);
            opened.project.file.created = made.map(projfile::date);
        }
        let out = projfile::write(&opened.project, &opened.state, last_opened)?;
        write_whole(to, &out).map_err(|e| io(e, to))?;
        Ok(left)
    }

    /// A copy of the project at `path` in `dir`, made (and so opened) now. It is read and written
    /// with the library let go of (a big project takes a while, and the screen lists the projects
    /// meanwhile), under a name the screen doesn't list, then given a free name with it held.
    pub(crate) fn duplicate_project(&self, path: &Path, dir: &Path) -> Result<PathBuf, FileError> {
        #[cfg(test)]
        tests::pause_at(path);
        let mut opened = projfile::read_path(path)?;
        let p = &mut opened.project;
        p.name = format!("{} {COPY}", p.name);
        // a copy is a project of its own: its own id, made now
        p.file.project = projfile::random_uuid();
        p.file.created = None;
        let now = self.inner.lock().stamp();
        let out = projfile::write(&opened.project, &opened.state, now.div_euclid(1000))?;
        let beside = dir.join(format!(".{}.saving", opened.project.file.project));
        write_whole(&beside, &out).map_err(|e| io(e, &beside))?;
        let mut st = self.inner.lock();
        let named = unused(dir, &safe_stem(&opened.project.name), Some(projfile::EXTENSION), None)
            .ok_or_else(|| FileError::Io { reason: "no free name for the copy".into() })
            .and_then(|to| std::fs::rename(&beside, &to).map(|()| to.clone()).map_err(|e| io(e, &to)));
        let to = match named {
            Ok(to) => to,
            Err(e) => {
                let _ = std::fs::remove_file(&beside);
                return Err(e);
            }
        };
        if let Some(id) = st.id_of(&to) {
            st.made.insert(id.clone(), now);
            st.settings.opened.insert(id, now);
            st.save_settings();
        }
        Ok(to)
    }

    /// A copy of the folder at `from` made at `to` (`depth` folders down), the projects in it all
    /// made at the moment `now`: copied with the library let go of, held a moment for each
    /// folder's dates.
    fn duplicate_folder(&self, from: &Path, to: &Path, depth: usize, now: i64) -> Result<(), FileError> {
        #[cfg(test)]
        tests::pause_at(from);
        std::fs::create_dir(to).map_err(|e| io(e, to))?;
        // the copy starts with the original's dates; what goes into it changes it now
        if let Ok(meta) = std::fs::metadata(from) {
            let holds = std::fs::read_dir(from)
                .is_ok_and(|mut l| l.any(|e| e.is_ok_and(|e| shown(&e.file_name().to_string_lossy()))));
            let mut st = self.inner.lock();
            if let (Some(from_id), Some(to_id)) = (st.id_of(from), st.id_of(to)) {
                let mut d = st.folder_dates(&from_id, &meta);
                if holds {
                    d.modified = now;
                }
                st.settings.folders.insert(to_id, d);
            }
        }
        if depth > MOST_DEPTH {
            return Ok(());
        }
        let mut first_error = None;
        for entry in std::fs::read_dir(from).map_err(|e| io(e, from))?.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if !shown(&name) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(entry.path()) else { continue };
            let result = if meta.is_dir() {
                self.duplicate_folder(&entry.path(), &to.join(&name), depth + 1, now)
            } else if is_project_file(&name) {
                // each project inside keeps its name: only the folder is the copy
                projfile::read_path(&entry.path()).map_err(FileError::from).and_then(|mut opened| {
                    opened.project.file.project = projfile::random_uuid();
                    opened.project.file.created = None;
                    let out = projfile::write(&opened.project, &opened.state, now.div_euclid(1000))?;
                    write_whole(&to.join(&name), &out).map_err(|e| io(e, &to.join(&name)))
                })
            } else {
                Ok(())
            };
            if let Err(e) = result {
                first_error.get_or_insert(e);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// As [`ProjectLibrary::import_file`], a PSD's `progress` told how far it is as its layers are
    /// taken in (and heard: false calls it off).
    pub(crate) fn import_told(
        &self,
        session: &Arc<crate::Session>,
        file_name: &str,
        bytes: Vec<u8>,
        picked: u32,
        progress: Option<Progress<'_>>,
    ) -> Result<ProjectImport, FileError> {
        let file_name = file_name.to_owned();
        let ending = Path::new(&file_name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if crate::psd_import::is_psd(&file_name, &bytes) {
            return self.import_psd(session, &file_name, &bytes, picked == 1, progress);
        }
        // brush files: the app's own kinds, and those the brush engines of the plugins on read
        let engines_read = || session.plugins().is_some_and(|p| p.brush_endings().contains(&ending));
        match ending.as_str() {
            e if crate::library_import::BRUSH_ENDINGS.contains(&e) || engines_read() => {
                return session
                    .import_brushes(bytes, file_name)
                    .map(|note| ProjectImport::Brushes { note })
                    .map_err(|e| FileError::NotAProject { reason: e.to_string() });
            }
            "palette" => {
                return session
                    .import_palette(bytes)
                    .map(|_| ProjectImport::Palette)
                    .map_err(|e| FileError::NotAProject { reason: e.to_string() });
            }
            "otf" | "ttf" | "ttc" => {
                let report = session.import_fonts(vec![crate::ImportFile { name: file_name, bytes }]);
                return match report.failed.first() {
                    Some(why) if report.families.is_empty() => Err(FileError::NotAProject { reason: why.clone() }),
                    _ => Ok(ProjectImport::Fonts),
                };
            }
            _ => {}
        }
        let summary = projfile::peek(&bytes)?;
        // (asked before the library is held: the session's state is locked for it)
        let free = session.memory_free();
        let mut st = self.inner.lock();
        let taken = st.project_ids().contains(&summary.id);
        let bytes = if taken {
            // a second copy of a project the library holds: an id of its own, the whole project read
            // and written again, so (as an open is) never one the memory free can't hold
            let len = bytes.len() as u64;
            if let Some(free) = free
                && len > free / crate::OPEN_SHARE
            {
                return Err(FileError::NotEnoughMemory {
                    reason: format!(
                        "the project takes {} MB and the device has {} MB free",
                        len.div_ceil(1 << 20),
                        free >> 20
                    ),
                });
            }
            let mut opened = projfile::read(&bytes)?;
            opened.project.file.project = projfile::random_uuid();
            projfile::write(&opened.project, &opened.state, st.stamp().div_euclid(1000))?
        } else {
            bytes
        };
        let dir = st.dir();
        std::fs::create_dir_all(&dir).map_err(|e| io(e, &dir))?;
        let to = unused(&dir, &safe_stem(&summary.name), Some(projfile::EXTENSION), None)
            .ok_or_else(|| FileError::Io { reason: "no free file name".into() })?;
        write_whole(&to, &bytes).map_err(|e| io(e, &to))?;
        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let id = st.id_in(&st.folder, &name);
        let now = st.stamp();
        st.settings.opened.insert(id.clone(), now);
        let open = st.folder.clone();
        st.touch_folder(&open);
        st.save_settings();
        Ok(ProjectImport::Project { id })
    }

    /// PSD `bytes` (a file named `file_name`) as a new project at the library's top: named after the
    /// file, its size the PSD's shrunk to fit the largest canvas, its rate the PSD's; a frame
    /// animation's scene looping. Opened now when `open` (its path returned).
    fn import_psd(
        &self,
        session: &crate::Session,
        file_name: &str,
        bytes: &[u8],
        open: bool,
        progress: Option<Progress<'_>>,
    ) -> Result<ProjectImport, FileError> {
        use tooncraft_engine::psdfile::build::new_project_told;
        let options = session.psd_options();
        let pictures = |b: &[u8]| crate::psd_import::picture(b);
        let now = self.inner.lock().stamp();
        let (project, imported) = new_project_told(bytes, file_name, (options, &pictures), now, progress)
            .map_err(|e| FileError::NotAProject { reason: crate::psd_import::reason(&e) })?;
        let mut state = EditState::default();
        state.looping.enabled = imported.frames;
        let file = projfile::write(&project, &state, now.div_euclid(1000))?;
        let mut st = self.inner.lock();
        let root = st.root.clone();
        std::fs::create_dir_all(&root).map_err(|e| io(e, &root))?;
        let to = unused(&root, &safe_stem(&project.name), Some(projfile::EXTENSION), None)
            .ok_or_else(|| FileError::Io { reason: "no free file name".into() })?;
        write_whole(&to, &file).map_err(|e| io(e, &to))?;
        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let id = st.id_in(&[], &name);
        st.made.insert(id.clone(), now);
        st.settings.opened.insert(id.clone(), now);
        st.save_settings();
        let path = if open {
            st.leave_select_mode();
            st.opened(&id)
        } else {
            None
        };
        let note = imported.missing_image.then(|| crate::psd_import::NO_FLATTENED_PICTURE.to_owned());
        Ok(ProjectImport::Psd { id, path, note })
    }
}

/// A project as plugins reach it (`gallery.list`): its file's path and what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DocumentFile {
    pub path: PathBuf,
    /// The project's own id (its file keeps it, through renames and moves).
    pub document: String,
    pub name: String,
    /// What it holds, as text: its file's size and when it was last written, which only a save
    /// that changed it moves (opened and left as it was, it isn't written).
    pub revision: String,
    /// The folder it is in, by its id; none at the top.
    pub stack: Option<String>,
    pub modified_ms: i64,
}

/// Where a project file brought in by a plugin goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Placing {
    /// At the library's top.
    New,
    /// Beside project `document`, in its folder.
    Beside(String),
    /// In project `document`'s place, which goes.
    Replace(String),
}

impl Inner {
    /// The projects of folder `dir` (`dir_id` its names) and of the folders in it, in the order
    /// the projects screen lists them (a folder's after it), into `out`.
    fn documents_in(&mut self, dir: &Path, dir_id: &[String], out: &mut Vec<DocumentFile>) {
        if dir_id.len() > MOST_DEPTH {
            return;
        }
        let entries = self.entries(dir, dir_id);
        let mut items: Vec<(LibraryItem, PathBuf)> = entries.iter().map(|e| (self.item(e), e.path.clone())).collect();
        let mut order: Vec<LibraryItem> = items.iter().map(|(i, _)| i.clone()).collect();
        sort(&mut order, self.settings.sort);
        let stack = (!dir_id.is_empty()).then(|| dir_id.join("/"));
        for item in order {
            let Some(at) = items.iter().position(|(i, _)| i.id == item.id) else { continue };
            let (item, path) = items.swap_remove(at);
            match item.kind {
                ItemKind::Folder => {
                    let inside: Vec<String> = item.id.split('/').map(str::to_owned).collect();
                    self.documents_in(&path, &inside, out);
                }
                ItemKind::Project => {
                    let Ok(meta) = std::fs::metadata(&path) else { continue };
                    let Some(summary) = self.summary(&path, &meta) else { continue };
                    out.push(DocumentFile {
                        revision: revision_of(&path, &meta),
                        path,
                        document: summary.id.clone(),
                        name: summary.name.clone(),
                        stack: stack.clone(),
                        modified_ms: millis(meta.modified()).unwrap_or(0),
                    });
                }
                ItemKind::Damaged => {}
            }
        }
    }
}

impl ProjectLibrary {
    /// Every project, those in folders too, in the order the projects screen lists them.
    pub(crate) fn documents(&self) -> Vec<DocumentFile> {
        let mut st = self.inner.lock();
        let root = st.root.clone();
        let mut out = Vec::new();
        st.documents_in(&root, &[], &mut out);
        out
    }

    /// The project file `bytes` (a plugin's) brought in as a project, placed and named so: a
    /// second copy of a project the library holds (but the one it replaces) given an id of its own.
    /// Its file's path. Not a project: refused.
    pub(crate) fn bring_in(&self, bytes: &[u8], placing: &Placing, name: Option<String>) -> Result<PathBuf, FileError> {
        let summary = projfile::peek(bytes)?;
        let documents = self.documents();
        let find = |id: &str| documents.iter().find(|d| d.document == id).cloned();
        let (dir, replaced) = match placing {
            Placing::New => (self.inner.lock().root.clone(), None),
            Placing::Beside(id) | Placing::Replace(id) => {
                let other = find(id).ok_or_else(|| FileError::Io { reason: format!("no project {id}") })?;
                let dir = other.path.parent().map(Path::to_path_buf).unwrap_or_else(|| self.inner.lock().root.clone());
                (dir, matches!(placing, Placing::Replace(_)).then_some(other))
            }
        };
        let taken =
            documents.iter().any(|d| d.document == summary.id && replaced.as_ref().is_none_or(|r| r.path != d.path));
        let renamed = name.as_ref().is_some_and(|n| *n != summary.name);
        let mut st = self.inner.lock();
        // (the one replaced may have been renamed since it was found)
        let replaced = replaced.map(|old| {
            let now = st.id_of(&old.path).and_then(|id| st.path_of(&st.now_at(&id)));
            now.unwrap_or(old.path)
        });
        let bytes = if taken || renamed {
            let mut opened = projfile::read(bytes)?;
            if taken {
                opened.project.file.project = projfile::random_uuid();
            }
            if let Some(name) = &name {
                opened.project.name.clone_from(name);
            }
            std::borrow::Cow::Owned(projfile::write(&opened.project, &opened.state, st.stamp().div_euclid(1000))?)
        } else {
            std::borrow::Cow::Borrowed(bytes)
        };
        let named = name.unwrap_or(summary.name);
        std::fs::create_dir_all(&dir).map_err(|e| io(e, &dir))?;
        // (never over a project another window has open)
        let _held = replaced.as_ref().map(|old| held::Hold::take(old)).transpose()?;
        let to = match &replaced {
            // in its place, under its file's name
            Some(old) => old.clone(),
            None => unused(&dir, &safe_stem(&named), Some(projfile::EXTENSION), None)
                .ok_or_else(|| FileError::Io { reason: "no free file name".into() })?,
        };
        write_whole(&to, &bytes).map_err(|e| io(e, &to))?;
        // (changes to the one it replaced)
        changes::forget(&to);
        if let Some(id) = st.id_of(&to) {
            let now = st.stamp();
            st.settings.opened.insert(id.clone(), now);
            let parent = Inner::parent_of(&id);
            st.touch_folder(&parent);
            st.save_settings();
        }
        Ok(to)
    }
}

#[uniffi::export]
impl ProjectLibrary {
    /// The project open in the editor when the app last closed, if it is still there: the app
    /// opens it again. Not one whose open never showed its first frame (the app went away while
    /// opening it, frozen or crashed by it): the projects screen shows instead, and
    /// [`ProjectLibrary::reopen_notice`] says why. Nor one another window has open.
    pub fn reopen(&self) -> Option<String> {
        let mut st = self.inner.lock();
        let last = st.settings.last.clone()?;
        // another window of the app has it open: this one starts on the projects screen (that window's
        // open may not be over yet: nothing went wrong with it)
        if st.path_of(&last).is_some_and(|p| held::free(&p).is_err()) {
            st.settings.opening = None;
            return None;
        }
        if st.settings.opening.as_deref() == Some(last.as_str()) {
            log::warn!("{last:?} isn't opened again: the app went away while it was opening");
            st.settings.last = None;
            st.settings.opening = None;
            st.save_settings();
            let name = Path::new(&last).file_stem().map_or_else(|| last.clone(), |s| s.to_string_lossy().into_owned());
            st.reopen_notice = Some(format!(
                "“{name}” wasn't opened again: the app closed while it was opening last time. If it happens again, \
                 please share the log (Help › Share Log)."
            ));
            return None;
        }
        let path = st.path_of(&last)?;
        if !path.is_file() {
            return None;
        }
        // its open starts again, and isn't over until its first frame shows
        st.settings.opening = Some(last);
        st.save_settings();
        Some(path.to_string_lossy().into_owned())
    }

    /// The projects screen shows, no project opening: a project that an app which ended in the middle
    /// left in two files (what was saved last beside the rest) is made one whole file again, on a
    /// thread of its own and after a while; called off at once as a project opens. The interface says
    /// so each time the screen comes on.
    pub fn finish_leftovers(&self) {
        let root = self.inner.lock().root.clone();
        crate::finishing::leftovers(root);
    }

    /// Why the project open when the app last closed wasn't opened again (told once).
    pub fn reopen_notice(&self) -> Option<String> {
        self.inner.lock().reopen_notice.take()
    }

    /// The project being opened has shown its first frame (`Session::project_shown`): the next
    /// run may open it again.
    pub fn settled(&self) {
        let mut st = self.inner.lock();
        if st.settings.opening.take().is_some() {
            st.save_settings();
        }
    }

    /// Leaving the editor begins, its project saved first: should the app be ended meanwhile (a save
    /// that seemed to take for ever), its next run starts on the projects screen, never in the project
    /// that is hard to leave. The project itself opens from there as ever.
    pub fn leaving(&self) {
        let mut st = self.inner.lock();
        if let Some(last) = st.settings.last.take() {
            st.settings.opening = None;
            st.left = Some(last);
            st.save_settings();
        }
    }

    /// The editor stays after all (its project couldn't be saved): the next run opens it again.
    pub fn stays(&self) {
        let mut st = self.inner.lock();
        if let Some(left) = st.left.take()
            && st.settings.last.is_none()
        {
            st.settings.last = Some(left);
            st.save_settings();
        }
    }

    /// The editor has closed its project (back to the projects screen).
    pub fn closed(&self) {
        let mut st = self.inner.lock();
        st.left = None;
        let opening = st.settings.opening.take().is_some();
        if st.settings.last.take().is_some() || opening {
            st.save_settings();
        }
    }

    /// A held cell starts a drag (as its long press puts the screen in select mode with it
    /// checked): every checked cell goes along, the held one first. False if `id` isn't shown.
    /// Times are seconds by any clock the interface keeps.
    pub fn drag_start(&self, id: String, now: f64) -> bool {
        let mut st = self.inner.lock();
        let items = st.items();
        if !items.iter().any(|i| i.id == id) {
            return false;
        }
        if !st.selecting {
            st.selecting = true;
            st.selected.clear();
        }
        st.selected.insert(id.clone());
        let mut ids = vec![id.clone()];
        ids.extend(items.iter().filter(|i| st.selected.contains(&i.id) && i.id != id).map(|i| i.id.clone()));
        let checked = std::mem::take(&mut st.selected);
        st.selecting = false;
        st.drag = Some(Drag { ids, over: DropTarget::Nowhere, since: now, checked });
        true
    }

    /// The drag is over `target` at `now`: resting on a folder long enough opens it; on the open
    /// folder's title, leaves it. What to draw (none without a drag).
    pub fn drag_over(&self, target: DropTarget, now: f64) -> Option<DragView> {
        let mut st = self.inner.lock();
        let mut drag = st.drag.clone()?;
        if drag.over != target {
            drag.over = target;
            drag.since = now;
        }
        let held = now - drag.since;
        let folder = st.openable(&drag.over, &drag.ids);
        let leaves = drag.over == DropTarget::Back && !st.folder.is_empty();
        let mut due = None;
        if held >= DRAG_OPEN_SECONDS && (folder.is_some() || leaves) {
            match &folder {
                Some(f) => st.folder = f.split('/').map(str::to_owned).collect(),
                None => {
                    st.folder.pop();
                }
            }
            st.search.clear();
            drag.over = DropTarget::Nowhere;
            drag.since = now;
        } else if folder.is_some() || leaves {
            let from = DRAG_OPEN_SECONDS - DRAG_FLICKER_SECONDS;
            let next = if held < from {
                from
            } else {
                (from + (((held - from) / DRAG_FLICKER_PHASE).floor() + 1.0) * DRAG_FLICKER_PHASE)
                    .min(DRAG_OPEN_SECONDS)
            };
            due = Some((next - held).max(0.0));
        }
        let target = st.openable(&drag.over, &drag.ids);
        let target_alpha = if target.is_some() { Inner::flicker(now - drag.since) } else { 1.0 };
        let view = DragView { ids: drag.ids.clone(), target, target_alpha, due };
        st.drag = Some(drag);
        Some(view)
    }

    /// The drag is let go over `target`: onto a folder the dragged items move into it; onto a
    /// project a new folder ("Unnamed", in the open folder) takes them and it, when all of them are
    /// projects from the open folder (else they move into the open folder); onto the ground they
    /// move into the open folder. When nothing moved the drag was called off.
    pub fn drag_drop(&self, target: DropTarget) -> Result<DropOutcome, FileError> {
        // (what is being renamed moves once it is)
        let onto = if let DropTarget::Item { id } = &target { Some(id.clone()) } else { None };
        for id in self.dragging().iter().chain(&onto) {
            self.after_renames(id);
        }
        let mut st = self.inner.lock();
        let target = match target {
            DropTarget::Item { id } => DropTarget::Item { id: st.now_at(&id) },
            other => other,
        };
        let Some(drag) = st.drag.take() else { return Ok(DropOutcome::Nothing) };
        // nothing moves with a project another window has open among it (what was checked stays so)
        let target_project = match &target {
            DropTarget::Item { id } => st.path_of(id).filter(|p| p.is_file()),
            _ => None,
        };
        let going: Vec<PathBuf> = drag.ids.iter().filter_map(|id| st.path_of(id)).chain(target_project).collect();
        if let Some(e) = going.iter().find_map(|p| held::all_free(p).err()) {
            st.selecting = true;
            st.selected = drag.checked;
            return Err(e);
        }
        let open = st.folder.clone();
        let items = st.items();
        let outcome = match &target {
            DropTarget::Item { id } if drag.ids.contains(id) => DropOutcome::Nothing,
            DropTarget::Item { id } => match items.iter().find(|i| i.id == *id).map(|i| i.kind) {
                Some(ItemKind::Folder) => {
                    let into: Vec<String> = id.split('/').map(str::to_owned).collect();
                    if st.move_into(&drag.ids, &into)? > 0 { DropOutcome::Moved } else { DropOutcome::Nothing }
                }
                Some(ItemKind::Project | ItemKind::Damaged) => {
                    let here = |d: &String| {
                        let parent: Vec<&str> = d.split('/').collect();
                        parent.len() == open.len() + 1 && parent.iter().zip(&open).all(|(a, b)| a == b)
                    };
                    let all_projects = drag.ids.iter().all(|d| here(d) && st.path_of(d).is_some_and(|p| p.is_file()));
                    if !all_projects {
                        if st.move_into(&drag.ids, &open)? > 0 { DropOutcome::Moved } else { DropOutcome::Nothing }
                    } else {
                        let dir = st.dir();
                        let to = unused(&dir, UNNAMED, None, None)
                            .ok_or_else(|| FileError::Io { reason: "no free folder name".into() })?;
                        std::fs::create_dir_all(&to).map_err(|e| io(e, &to))?;
                        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        let folder_id = st.id_in(&open, &name);
                        st.folder_made(&folder_id);
                        st.touch_folder(&open);
                        let mut both = drag.ids.clone();
                        both.push(id.clone());
                        let into: Vec<String> = folder_id.split('/').map(str::to_owned).collect();
                        st.move_into(&both, &into)?;
                        DropOutcome::NewFolder { id: folder_id }
                    }
                }
                None => DropOutcome::Nothing,
            },
            DropTarget::Ground => {
                if st.move_into(&drag.ids, &open)? > 0 {
                    DropOutcome::Moved
                } else {
                    DropOutcome::Nothing
                }
            }
            DropTarget::Back | DropTarget::Nowhere => DropOutcome::Nothing,
        };
        if outcome == DropOutcome::Nothing {
            st.selecting = true;
            st.selected = drag.checked;
        }
        Ok(outcome)
    }

    /// The drag is called off: nothing moves, select mode comes back with what was checked.
    pub fn drag_cancel(&self) {
        let mut st = self.inner.lock();
        if let Some(drag) = st.drag.take() {
            st.selecting = true;
            st.selected = drag.checked;
        }
    }

    /// What a drag at `x`, `y` is over, the point from the cells' area's top left (`width` ×
    /// `height`), the area scrolled by `scroll`: above it the open folder's title (its back
    /// button); in it a cell (a folder only by its middle part, else the ground) or the ground;
    /// elsewhere nothing.
    pub fn drop_target(&self, width: f32, height: f32, x: f32, y: f32, scroll: f32) -> DropTarget {
        let mut st = self.inner.lock();
        let p = crate::projects::title_hit(width, x, y);
        if y < 0.0 {
            return if p && !st.folder.is_empty() { DropTarget::Back } else { DropTarget::Nowhere };
        }
        if y > height || x < 0.0 || x > width {
            return DropTarget::Nowhere;
        }
        let items = st.items();
        let list = st.view == ViewMode::List;
        match crate::projects::cell_at(width, list, items.len() as u32, x, y + scroll) {
            Some(hit) => match items.get(hit.index as usize) {
                Some(i) if i.kind == ItemKind::Folder && !hit.middle => DropTarget::Ground,
                Some(i) => DropTarget::Item { id: i.id.clone() },
                None => DropTarget::Ground,
            },
            None => DropTarget::Ground,
        }
    }

    /// The scroll that brings item `id` into sight (as [`crate::projects::scroll_to_show`] says)
    /// in the cells' area `width` × `height`, scrolled `scroll` now, as the screen shows its items
    /// (sorted and searched, grid or list); none while the open folder doesn't show it.
    pub fn scroll_to_item(&self, id: String, width: f32, height: f32, scroll: f32) -> Option<f32> {
        let mut st = self.inner.lock();
        let items = st.items();
        let index = items.iter().position(|i| i.id == id)?;
        let (list, count) = (st.view == ViewMode::List, items.len());
        Some(crate::projects::scroll_to_show(width, height, list, count as u32, index as u32, scroll))
    }

    /// What is being dragged (nothing without a drag).
    pub fn dragging(&self) -> Vec<String> {
        self.inner.lock().drag.as_ref().map(|d| d.ids.clone()).unwrap_or_default()
    }

    /// The library's folder.
    pub fn root(&self) -> String {
        self.inner.lock().root.to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library in a folder of its own, gone when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        /// A library that has been used before (its demo given).
        fn new(name: &str) -> Scratch {
            let s = Scratch::fresh(name);
            std::fs::write(s.0.join(SETTINGS), br#"{"v": 1, "demoHidden": true}"#).unwrap();
            s
        }

        /// A library never opened: the first launch.
        fn fresh(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("tooncraft-library-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn library(&self) -> Arc<ProjectLibrary> {
            ProjectLibrary::new(self.0.to_string_lossy().into_owned())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn config(name: &str, width: u32, height: u32, fps: u32) -> ProjectConfig {
        ProjectConfig { name: name.into(), width, height, fps, keyframing: false }
    }

    fn names(l: &ProjectLibrary) -> Vec<String> {
        l.view().items.iter().map(|i| i.name.clone()).collect()
    }

    /// Pictures being made that wait at [`pause_at`] (their file's path) until told to go on.
    static PAUSES: Mutex<Vec<(PathBuf, std::sync::mpsc::Receiver<()>)>> = Mutex::new(Vec::new());

    /// A picture of `path` being made waits here, with the library let go of, if a test said so.
    pub(super) fn pause_at(path: &Path) {
        let paused = {
            let mut p = PAUSES.lock();
            p.iter().position(|(q, _)| q == path).map(|i| p.swap_remove(i).1)
        };
        if let Some(go_on) = paused {
            let _ = go_on.recv_timeout(std::time::Duration::from_secs(20));
        }
    }

    /// A project's picture being made (a project without one of its own is read whole and drawn
    /// for its cell, which took most of a second on a slow phone) doesn't hold the library: the
    /// interface's thread lists the projects meanwhile, and the picture comes all the same.
    #[test]
    fn a_picture_being_made_holds_no_one_else_up() {
        let dir = Scratch::new("picture-unheld");
        let l = dir.library();
        let path = l.create(config("Walk", 640, 360, 12)).unwrap();
        let id = l.view().items[0].id.clone();
        let (go_on, wait) = std::sync::mpsc::channel();
        PAUSES.lock().push((PathBuf::from(&path), wait));
        let making = {
            let l = Arc::clone(&l);
            let id = id.clone();
            std::thread::spawn(move || l.thumbnail(id, 48, 27))
        };
        // until the picture's thread waits with the library let go of
        let started = std::time::Instant::now();
        while PAUSES.lock().iter().any(|(q, _)| q == Path::new(&path)) {
            assert!(started.elapsed().as_secs() < 10, "the picture was never begun");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let (told, listed) = std::sync::mpsc::channel();
        {
            let l = Arc::clone(&l);
            std::thread::spawn(move || told.send(names(&l)));
        }
        assert_eq!(listed.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), ["Walk"]);
        go_on.send(()).unwrap();
        let t = making.join().unwrap().unwrap();
        assert_eq!((t.width, t.height), (48, 27));
    }

    /// What the library lists (asked on a thread of its own, as the screen's) while `work` runs on
    /// another and waits at `path` (see [`pause_at`]), and what `work` returned once let go on.
    fn listed_while_waiting_at<T: Send + 'static>(
        l: &Arc<ProjectLibrary>,
        path: &Path,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> (Vec<String>, T) {
        let (go_on, wait) = std::sync::mpsc::channel();
        PAUSES.lock().push((path.to_path_buf(), wait));
        let working = std::thread::spawn(work);
        let started = std::time::Instant::now();
        while PAUSES.lock().iter().any(|(q, _)| q == path) {
            assert!(started.elapsed().as_secs() < 10, "the work never came to {path:?}");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let (told, listed) = std::sync::mpsc::channel();
        {
            let l = Arc::clone(l);
            std::thread::spawn(move || told.send(names(&l)));
        }
        let listed = listed.recv_timeout(std::time::Duration::from_secs(5));
        go_on.send(()).unwrap();
        let done = working.join().unwrap();
        (listed.expect("the library was held while its files were worked on"), done)
    }

    /// Duplicate and Delete read, write and take away files with the library let go of (#66): the
    /// screen lists the projects while a big project is copied or deleted (the interface runs them
    /// off its own thread), and the copy comes in under its name with nothing left beside it.
    #[test]
    fn duplicate_and_delete_work_on_files_with_the_library_let_go_of() {
        let dir = Scratch::new("file-work-unheld");
        let l = dir.library();
        let path = PathBuf::from(l.create(config("Walk", 64, 36, 12)).unwrap());
        std::fs::create_dir(dir.0.join("Shelf")).unwrap();
        l.create(config("Pan", 64, 36, 12)).unwrap();
        let pan = dir.0.join("Pan.tsproj");
        std::fs::rename(&pan, dir.0.join("Shelf").join("Pan.tsproj")).unwrap();
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        assert_eq!(sorted(names(&l)), ["Shelf", "Walk"]);
        // a project copied
        l.long_press("Walk.tsproj".into());
        let copying = Arc::clone(&l);
        let (listed, done) = listed_while_waiting_at(&l, &path, move || copying.duplicate_selected());
        assert_eq!(sorted(listed), ["Shelf", "Walk"]);
        done.unwrap();
        assert_eq!(sorted(names(&l)), ["Shelf", "Walk", "Walk Copy"]);
        let left: Vec<String> = std::fs::read_dir(&dir.0)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !shown(n))
            .collect();
        assert!(left.iter().all(|n| n == SETTINGS), "left beside the copy: {left:?}");
        // a folder copied
        l.long_press("Shelf".into());
        let copying = Arc::clone(&l);
        let shelf = dir.0.join("Shelf");
        let (listed, done) = listed_while_waiting_at(&l, &shelf, move || copying.duplicate_selected());
        assert_eq!(sorted(listed), ["Shelf", "Walk", "Walk Copy"]);
        done.unwrap();
        assert!(dir.0.join("Shelf Copy").join("Pan.tsproj").is_file());
        // the copies deleted
        let copy = dir.0.join("Walk Copy.tsproj");
        let deleting = Arc::clone(&l);
        let (listed, done) = listed_while_waiting_at(&l, &copy, move || {
            deleting.delete_items(vec!["Walk Copy.tsproj".into(), "Shelf Copy".into()])
        });
        assert_eq!(listed.len(), 4, "{listed:?}");
        done.unwrap();
        assert_eq!(sorted(names(&l)), ["Shelf", "Walk"]);
        assert!(!copy.exists() && !dir.0.join("Shelf Copy").exists());
    }

    impl ProjectLibrary {
        /// Moves `ids` into `into` as a drop does; how many moved.
        fn with_inner_move(&self, ids: &[String], into: &[String]) -> usize {
            self.inner.lock().move_into(ids, into).unwrap()
        }
    }

    /// A rename shows at once; the file is written again with the library let go of, everything else
    /// going on meanwhile, and what is asked of the project before it is over waits for it.
    #[test]
    fn a_rename_shows_at_once_and_holds_no_one_up() {
        let dir = Scratch::new("rename-aside");
        let l = dir.library();
        let walk = PathBuf::from(l.create(config("Walk", 64, 48, 24)).unwrap());
        let id = "Walk.tsproj".to_owned();
        let (go_on, wait) = std::sync::mpsc::channel();
        PAUSES.lock().push((walk.clone(), wait));
        l.show_renamed(id.clone(), " Stroll ".into());
        let job = std::thread::spawn({
            let (l, id) = (Arc::clone(&l), id.clone());
            move || l.rename(id, "Stroll".into())
        });
        while !PAUSES.lock().iter().all(|(p, _)| *p != walk) {
            std::thread::yield_now();
        }
        assert_eq!(names(&l), ["Stroll"]);
        l.add_folder().unwrap();
        l.create(config("Run", 64, 48, 24)).unwrap();
        // to be opened as it is renamed: opened where it is after
        let TapOutcome::OpenProject { path } = l.tap(id.clone()) else { panic!("not opened") };
        let opened = std::thread::spawn({
            let l = Arc::clone(&l);
            move || l.renamed_path(path)
        });
        // renamed again before that one is over, by the id it still has
        l.show_renamed(id.clone(), "March".into());
        assert!(names(&l).contains(&"March".to_owned()));
        let again = std::thread::spawn({
            let (l, id) = (Arc::clone(&l), id.clone());
            move || {
                job.join().unwrap().unwrap();
                l.rename(id, "March".into())
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(walk.is_file() && !opened.is_finished() && !again.is_finished());
        go_on.send(()).unwrap();
        assert_eq!(again.join().unwrap().unwrap(), "March.tsproj");
        assert_eq!(opened.join().unwrap(), dir.0.join("March.tsproj").to_string_lossy());
        assert!(names(&l).contains(&"March".to_owned()) && !walk.exists());
        assert_eq!(projfile::peek_path(&dir.0.join("March.tsproj")).unwrap().name, "March");
        // opened by the tap: the one open last, under the name it has now
        assert_eq!(l.inner.lock().settings.last.as_deref(), Some("March.tsproj"));
        // named again by the id it had, its field open since before: nothing is left waiting for it
        l.show_renamed(id.clone(), "April".into());
        assert!(names(&l).contains(&"April".to_owned()));
        assert_eq!(l.rename(id.clone(), "April".into()).unwrap(), "April.tsproj");
        assert!(l.inner.lock().naming.is_empty());
        // deleted by the id it had: that is the one it means
        l.delete_items(vec![id]).unwrap();
        assert!(!dir.0.join("April.tsproj").exists());
        assert!(!dir.0.join(".Walk.tsproj.renaming").exists());
    }

    /// A rename that fails puts the old name back, and the file is as it was.
    #[test]
    fn a_rename_that_fails_puts_the_old_name_back() {
        let dir = Scratch::new("rename-fails");
        let l = dir.library();
        let walk = PathBuf::from(l.create(config("Walk", 64, 48, 24)).unwrap());
        let whole = std::fs::read(&walk).unwrap();
        l.show_renamed("Walk.tsproj".into(), "Stroll".into());
        assert_eq!(names(&l), ["Stroll"]);
        // the file can't be read as it comes to it
        std::fs::write(&walk, &whole[..whole.len() / 2]).unwrap();
        assert!(l.rename("Walk.tsproj".into(), "Stroll".into()).is_err());
        std::fs::write(&walk, &whole).unwrap();
        assert_eq!(names(&l), ["Walk"]);
        assert!(!dir.0.join("Stroll.tsproj").exists() && !dir.0.join(".Walk.tsproj.renaming").exists());
    }

    /// A project another window has open: this one starts on the projects screen (its open there not
    /// over yet is no crash to tell of), says so in one line when it is picked, and never renames,
    /// moves, deletes or replaces it, nor the folder it is in.
    #[test]
    fn a_project_open_in_another_window_is_said_so_and_left_alone() {
        let dir = Scratch::new("elsewhere");
        let first = dir.library();
        first.create(config("Run", 64, 48, 24)).unwrap();
        let walk = PathBuf::from(first.create(config("Walk", 64, 48, 24)).unwrap());
        let whole = std::fs::read(&walk).unwrap();
        let other = held::tests::open_in_another_window(&walk);

        let l = dir.library();
        assert_eq!((l.reopen(), l.reopen_notice()), (None, None));
        let id = "Walk.tsproj".to_owned();
        let told = TapOutcome::OpenElsewhere { told: "\u{201c}Walk\u{201d} is open in another window.".into() };
        assert_eq!(l.tap(id.clone()), told);
        l.long_press(id.clone());
        assert_eq!(l.edit_selected(), told);
        l.set_selecting(false);
        let refused = |r: Result<(), FileError>| assert!(matches!(r, Err(FileError::OpenElsewhere { .. })), "{r:?}");
        refused(l.rename(id.clone(), "Stroll".into()).map(|_| ()));
        let shots = l.add_folder().unwrap();
        for target in [DropTarget::Item { id: shots.clone() }, DropTarget::Item { id: "Run.tsproj".into() }] {
            assert!(l.drag_start(id.clone(), 0.0));
            refused(l.drag_drop(target).map(|_| ()));
        }
        // nor one dropped onto it (it would go into a folder with it)
        l.set_selecting(false);
        assert!(l.drag_start("Run.tsproj".into(), 0.0));
        refused(l.drag_drop(DropTarget::Item { id: id.clone() }).map(|_| ()));
        l.set_selecting(false);
        let document = l.documents().into_iter().find(|d| d.path == walk).unwrap().document;
        refused(l.bring_in(&whole, &Placing::Replace(document), None).map(|_| ()));
        // of two, the one that is free goes
        refused(l.delete_items(vec![id.clone(), "Run.tsproj".into()]));
        assert!(!dir.0.join("Run.tsproj").exists());
        assert_eq!(std::fs::read(&walk).unwrap(), whole);
        drop(other);

        // let go of there: it is this window's to open and move again
        assert!(l.drag_start(id, 0.0));
        assert_eq!(l.drag_drop(DropTarget::Item { id: shots.clone() }).unwrap(), DropOutcome::Moved);
        let inside = dir.0.join(&shots).join("Walk.tsproj");
        let other = held::tests::open_in_another_window(&inside);
        refused(l.rename(shots.clone(), "Shots".into()).map(|_| ()));
        refused(l.delete_items(vec![shots.clone()]));
        assert_eq!(std::fs::read(&inside).unwrap(), whole);
        drop(other);
        let shots = l.rename(shots, "Shots".into()).unwrap();
        assert!(matches!(l.tap(shots), TapOutcome::OpenedFolder));
        assert!(matches!(l.tap("Shots/Walk.tsproj".into()), TapOutcome::OpenProject { .. }));
    }

    #[test]
    fn a_project_whose_open_never_showed_isnt_opened_again_and_the_screen_says_why() {
        let dir = Scratch::new("opening");
        let l = dir.library();
        let path = l.create(config("Heavy", 64, 64, 24)).unwrap();
        // the app went away before the project's first frame showed (its open froze or crashed
        // it): the next run shows the projects screen, once, and says so
        let next = dir.library();
        assert_eq!(next.reopen(), None);
        let told = next.reopen_notice().unwrap();
        assert!(told.contains("“Heavy”") && told.contains("Share Log"), "{told}");
        assert_eq!(next.reopen_notice(), None, "told once");
        let after = dir.library();
        assert_eq!((after.reopen(), after.reopen_notice()), (None, None), "and not again after");
        // opened from the screen and shown: the run after opens it again, and so on while each
        // reopen shows
        let id = after.view().items[0].id.clone();
        assert_eq!(after.tap(id), TapOutcome::OpenProject { path: path.clone() });
        after.settled();
        let again = dir.library();
        assert_eq!(again.reopen(), Some(path.clone()));
        again.settled();
        assert_eq!(dir.library().reopen(), Some(path.clone()));
        // a reopen that never showed: not again
        assert_eq!(dir.library().reopen(), None);
        // closing the editor while opening doesn't count against it
        let id = dir.library().view().items[0].id.clone();
        let l = dir.library();
        assert_eq!(l.tap(id), TapOutcome::OpenProject { path });
        l.closed();
        let l = dir.library();
        assert_eq!((l.reopen(), l.reopen_notice()), (None, None));
    }

    #[test]
    fn a_new_project_is_listed_with_its_size_and_opens_again_next_time() {
        let dir = Scratch::new("create");
        let l = dir.library();
        let v = l.view();
        assert_eq!((v.title.as_str(), v.in_folder, v.selecting, v.items.len()), ("Projects", false, false, 0));
        assert_eq!((v.sort, v.view), (SortOrder::LastModified, ViewMode::Grid));
        let path = l.create(config("Walk", 640, 360, 12)).unwrap();
        let item = l.view().items[0].clone();
        assert_eq!(
            (item.kind, item.name.as_str(), item.detail.as_str()),
            (ItemKind::Project, "Walk", "640 x 360px 12fps")
        );
        assert_eq!((item.width, item.height, item.fps), (640, 360, 12));
        assert!(item.created > 1_700_000_000_000 && item.size > 0);
        // its picture: the white paper of a new project, cut to the cell
        let t = l.thumbnail(item.id.clone(), 48, 48).unwrap();
        assert_eq!((t.width, t.height, &t.pixels[..4]), (48, 48, &[255u8, 255, 255, 255][..]));
        assert!(l.thumbnail("Nothing.tsproj".into(), 10, 10).is_none());
        assert!(l.thumbnail("../escape".into(), 10, 10).is_none());
        // the next run opens it again (once its first frame showed), until the editor closes it
        l.settled();
        assert_eq!(dir.library().reopen(), Some(path.clone()));
        l.closed();
        assert_eq!(dir.library().reopen(), None);
        // "Scene 1" with "Layer 1" holding no drawing yet: frame 1 is empty until drawn on
        let made = projfile::read(&std::fs::read(&path).unwrap()).unwrap().project;
        let scene = &made.scenes[0];
        assert_eq!((scene.name.as_str(), scene.fps, scene.layers.len()), ("Scene 1", 12, 1));
        assert_eq!(scene.layers[0].name, "Layer 1");
        assert!(scene.layers[0].drawings.is_empty());
        // a tap opens it, and it is the one to reopen
        assert_eq!(l.tap(item.id), TapOutcome::OpenProject { path: path.clone() });
        l.settled();
        assert_eq!(dir.library().reopen(), Some(path));
        // the keyframing workflow gives the scene its own: drawings five seconds long (300 frames at
        // 60 fps) from the first frame, the frames 960 / 510 wide; the timeline frame by frame
        let kf = l.create(ProjectConfig { keyframing: true, ..config("Keys", 1280, 720, 60) }).unwrap();
        let opened = projfile::read(&std::fs::read(kf).unwrap()).unwrap();
        let own = opened.state.scene_view(0);
        assert!(!opened.state.keyframe_mode && own.keyframing && own.first_frame_start);
        assert_eq!(own.drawing_length, 300);
        assert!((own.frame_width - 960.0 / 510.0).abs() < 1e-3);
    }

    #[test]
    fn the_sheet_keeps_four_recent_sizes_and_checks_its_values() {
        let dir = Scratch::new("recent");
        let l = dir.library();
        assert!(l.recent_configs().is_empty());
        for (w, h) in [(100, 100), (200, 100), (100, 100), (300, 300), (400, 400), (500, 500)] {
            l.create(config("", w, h, 24)).unwrap();
        }
        let recent: Vec<(u32, u32)> = l.recent_configs().iter().map(|c| (c.width, c.height)).collect();
        assert_eq!(recent, [(500, 500), (400, 400), (300, 300), (100, 100)]);
        // kept between runs
        assert_eq!(dir.library().recent_configs(), l.recent_configs());
        // a blank name is "Unnamed"; the files get names of their own
        assert!(names(&l).iter().all(|n| n == UNNAMED));
        assert!(dir.0.join("Unnamed 6.tsproj").is_file());
        let c = checked_project_config(config("  ", 0, 9000, 99));
        assert_eq!((c.name.as_str(), c.width, c.height, c.fps), ("Unnamed", 1, 4096, 60));
        assert_eq!(number_from_text("1,920 px".into(), 1, 4096, 5), 1920);
        assert_eq!(number_from_text("".into(), 1, 4096, 5), 5);
        assert_eq!(number_from_text("99999999999".into(), 1, 4096, 5), 4096);
        assert_eq!((fps_at(0.0), fps_at(1.0), fps_at(f32::NAN)), (1, 60, 1));
        assert_eq!(fps_at(fps_slider(24)), 24);
        let presets = project_presets();
        assert_eq!(presets.len(), 4);
        assert!(presets[2].keyframing && presets[2].fps == 60);
        assert_eq!(config_labels(presets[1].clone()), ["3840 x 2160 px", "24 fps"]);
        assert_eq!(default_project_config(), config(UNNAMED, 1920, 1080, 24));
    }

    #[test]
    fn sorting_and_searching_order_the_cells() {
        let dir = Scratch::new("sort");
        let l = dir.library();
        for name in ["beta", "Alpha", "gamma"] {
            l.create(config(name, 64, 64, 24)).unwrap();
        }
        let folder = l.add_folder().unwrap();
        assert_eq!(folder, "Unnamed");
        // when each was last opened, oldest first (a project by when it was opened, a folder by
        // when what it holds changed: now)
        let later = 4_000_000_000_000;
        for (i, name) in ["gamma.tsproj", "Alpha.tsproj", "beta.tsproj"].iter().enumerate() {
            l.inner.lock().settings.opened.insert((*name).to_owned(), later + i as i64 * 1000);
        }
        // last modified: beta, Alpha, gamma, then the folder
        assert_eq!(names(&l), ["beta", "Alpha", "gamma", "Unnamed"]);
        // opening one, even without a change, takes it to the front
        l.inner.lock().settings.opened.insert("gamma.tsproj".into(), later + 10_000);
        assert_eq!(names(&l)[0], "gamma");
        l.set_sort(SortOrder::Name);
        assert_eq!(names(&l), ["Alpha", "beta", "gamma", "Unnamed"]);
        l.set_sort(SortOrder::Kind);
        assert_eq!(names(&l), ["Unnamed", "Alpha", "beta", "gamma"]);
        l.set_sort(SortOrder::LastCreated);
        assert_eq!(l.view().items.len(), 4);
        l.set_view_mode(ViewMode::List);
        assert_eq!(l.view().view, ViewMode::List);
        // the order is kept between runs, the grid comes back at every launch
        let again = dir.library().view();
        assert_eq!((again.sort, again.view), (SortOrder::LastCreated, ViewMode::Grid));
        l.set_sort(SortOrder::Name);
        l.set_search("A".into());
        assert_eq!(names(&l), ["Alpha", "beta", "gamma", "Unnamed"]);
        l.set_search(" GAM ".into());
        assert_eq!(names(&l), ["gamma"]);
        l.set_search(String::new());
        // names in a file browser's order: numbers by value, case aside; damaged files last
        use std::cmp::Ordering::{Greater, Less};
        assert_eq!(natural_order("Shot 2", "Shot 10"), Less);
        assert_eq!(natural_order("shot 10", "Shot 9b"), Greater);
        assert_eq!(natural_order("a", "B"), Less);
        assert_eq!(natural_order("Walk 007", "Walk 7a"), Less);
        std::fs::write(dir.0.join("aaa.tsproj"), b"not a project").unwrap();
        l.create(config("Shot 10", 32, 32, 24)).unwrap();
        l.create(config("Shot 2", 32, 32, 24)).unwrap();
        assert_eq!(names(&l), ["Alpha", "beta", "gamma", "Shot 2", "Shot 10", "Unnamed", "Corrupted"]);
        l.set_sort(SortOrder::LastModified);
        assert_eq!(names(&l).last().map(String::as_str), Some("Corrupted"));
        // the folder says how much it holds
        assert_eq!(l.view().items.iter().find(|i| i.kind == ItemKind::Folder).unwrap().detail, "0 items");
    }

    #[test]
    fn a_folders_dates_move_only_when_something_goes_in_or_out() {
        let dir = Scratch::new("folder-dates");
        let l = dir.library();
        // the library's clock set to a second's start: each date after the one before by a millisecond
        let ms = 4_000_000_000_000_i64;
        l.inner.lock().clock = ms;
        let dates = |l: &ProjectLibrary, id: &str| {
            l.view().items.iter().find(|i| i.id == id).map(|i| (i.modified, i.created)).unwrap()
        };
        let a = l.rename(l.add_folder().unwrap(), "A".into()).unwrap();
        let b = l.rename(l.add_folder().unwrap(), "B".into()).unwrap();
        assert_eq!((dates(&l, &a), dates(&l, &b)), ((ms + 1, ms + 1), (ms + 2, ms + 2)));
        assert_eq!(names(&l), ["B", "A"]);
        // a project made in a folder changes it
        l.tap(a.clone());
        let one = l.create(config("One", 16, 16, 24)).unwrap();
        l.back();
        assert_eq!(dates(&l, &a), (ms + 4, ms + 1));
        assert_eq!(names(&l), ["A", "B"]);
        l.tap(b.clone());
        l.create(config("Two", 16, 16, 24)).unwrap();
        l.back();
        assert_eq!(names(&l), ["B", "A"]);
        // the project in A saved again (as the editor saves: beside, then over) a moment later, and
        // renamed: A doesn't move (its directory's time does)
        std::thread::sleep(std::time::Duration::from_millis(40));
        let bytes = std::fs::read(&one).unwrap();
        crate::write_whole(Path::new(&one), &bytes).unwrap();
        l.rename("A/One.tsproj".into(), "Uno".into()).unwrap();
        assert_eq!(names(&l), ["B", "A"]);
        assert_eq!(dates(&l, &a), (ms + 4, ms + 1));
        // the next run: the same, made dates in whole seconds as the settings keep them
        let again = dir.library();
        assert_eq!(names(&again), ["B", "A"]);
        assert_eq!(dates(&again, &a), (ms + 4, ms));
        drop(again);
        // deleted from a folder: it changed
        l.delete_items(vec!["A/Uno.tsproj".into()]).unwrap();
        assert_eq!(dates(&l, &a), (ms + 7, ms + 1));
        assert_eq!(names(&l), ["A", "B"]);
        // moved: the folder left and the one gone into both changed, in that order
        assert_eq!(l.with_inner_move(&["B/Two.tsproj".into()], std::slice::from_ref(&a)), 1);
        assert_eq!((dates(&l, &b).0, dates(&l, &a).0), (ms + 8, ms + 9));
        assert_eq!(names(&l), ["A", "B"]);
        // a folder copied: the copy made when the folder was, changed now (it holds something)
        l.long_press(a.clone());
        l.duplicate_selected().unwrap();
        assert_eq!(dates(&l, "A Copy"), (ms + 10, ms + 1));
        assert_eq!(names(&l), ["A Copy", "A", "B"]);
        l.set_sort(SortOrder::LastCreated);
        assert_eq!(names(&l), ["B", "A", "A Copy"]);
        l.set_sort(SortOrder::LastModified);
        // renamed: its dates go with it
        let was = dates(&l, &b);
        let c = l.rename(b.clone(), "C".into()).unwrap();
        assert_eq!(dates(&l, &c), was);
        // a folder made by hand: its directory's times when first seen, kept from then on
        std::fs::create_dir(dir.0.join("Hand")).unwrap();
        let hand = dates(&l, "Hand");
        std::thread::sleep(std::time::Duration::from_millis(40));
        std::fs::write(dir.0.join("Hand").join("x.tsproj"), b"not a project").unwrap();
        assert_eq!(dates(&l, "Hand"), hand);
        // a folder deleted: its dates forgotten
        l.delete_items(vec![c.clone()]).unwrap();
        assert!(!l.inner.lock().settings.folders.contains_key(&c));
        let kept: Value = serde_json::from_slice(&std::fs::read(dir.0.join(SETTINGS)).unwrap()).unwrap();
        assert_eq!(kept["folders"]["A"]["m"].as_i64(), Some(ms + 9));
        assert_eq!(kept["folders"]["A"]["c"].as_i64(), Some(ms / 1000));
        assert!(kept["folders"].get("C").is_none());
    }

    #[test]
    fn folders_open_hold_their_own_projects_and_go_back() {
        let dir = Scratch::new("folders");
        let l = dir.library();
        let id = l.add_folder().unwrap();
        let id = l.rename(id, "Scenes".into()).unwrap();
        assert_eq!(id, "Scenes");
        assert_eq!(l.tap(id.clone()), TapOutcome::OpenedFolder);
        let v = l.view();
        assert_eq!((v.title.as_str(), v.in_folder, v.items.len()), ("Scenes", true, 0));
        let path = l.create(config("Inside", 32, 32, 24)).unwrap();
        assert!(Path::new(&path).starts_with(dir.0.join("Scenes")));
        assert_eq!(l.view().items[0].id, "Scenes/Inside.tsproj");
        assert!(l.back());
        assert!(!l.back());
        assert_eq!(l.view().items[0].detail, "1 item");
        // renaming the folder takes the project to reopen along
        l.rename("Scenes".into(), "Shots".into()).unwrap();
        l.settled();
        assert_eq!(dir.library().reopen(), Some(dir.0.join("Shots").join("Inside.tsproj").to_string_lossy().into()));
        // a second folder of the same name gets one of its own
        let other = l.add_folder().unwrap();
        assert_eq!(l.rename(other, "Shots".into()).unwrap(), "Shots 2");
    }

    #[test]
    fn select_mode_checks_cells_and_its_bar_acts_on_them() {
        let dir = Scratch::new("select");
        let l = dir.library();
        l.create(config("One", 32, 32, 24)).unwrap();
        l.create(config("Two", 32, 32, 24)).unwrap();
        // the one made last first, however close together they were made
        assert_eq!(names(&l), ["Two", "One"]);
        let none = l.view().actions;
        assert!(!none.edit && !none.rename && !none.export && !none.duplicate && !none.delete);
        // a long press: select mode with that cell checked
        l.long_press("One.tsproj".into());
        let v = l.view();
        assert!(v.selecting);
        assert_eq!(v.items.iter().filter(|i| i.selected).count(), 1);
        assert_eq!(v.actions, SelectActions { edit: true, rename: true, export: true, duplicate: true, delete: true });
        assert_eq!(l.tap("Two.tsproj".into()), TapOutcome::Toggled);
        let two = l.view().actions;
        assert!(!two.edit && !two.rename && !two.export && two.duplicate && two.delete);
        // export takes exactly one project
        assert_eq!(l.tap("Two.tsproj".into()), TapOutcome::Toggled);
        let files = l.export_selected();
        assert_eq!(files.len(), 1);
        assert!(files.iter().any(|f| f.file_name == "One.tsproj"));
        assert!(!l.view().selecting);
        // duplicate: one copy (of the first checked as shown, however many are and in whatever
        // order they were checked), beside it, an id of its own, made now and so first
        l.long_press("One.tsproj".into());
        l.tap("Two.tsproj".into());
        l.duplicate_selected().unwrap();
        assert!(!dir.0.join("One Copy.tsproj").exists());
        assert!(!l.view().selecting);
        let copy = dir.0.join("Two Copy.tsproj");
        let a = projfile::peek(&std::fs::read(dir.0.join("Two.tsproj")).unwrap()).unwrap();
        let b = projfile::peek(&std::fs::read(&copy).unwrap()).unwrap();
        assert_eq!(b.name, "Two Copy");
        assert_ne!(a.id, b.id);
        assert_eq!(names(&l), ["Two Copy", "Two", "One"]);
        // rename: the name inside and the file
        let id = l.rename("Two Copy.tsproj".into(), "Three".into()).unwrap();
        assert_eq!(id, "Three.tsproj");
        assert!(!copy.exists());
        assert!(names(&l).contains(&"Three".to_owned()));
        // edit opens the one checked project
        l.set_selecting(true);
        l.tap(id.clone());
        assert_eq!(l.selected_one().map(|i| i.name), Some("Three".to_owned()));
        let TapOutcome::OpenProject { path } = l.edit_selected() else { panic!("Edit opens it") };
        assert!(path.ends_with("Three.tsproj"));
        assert!(!l.view().selecting);
        // delete: the alert names the one item (several: the selected projects), select mode ends
        // at once; then gone for good, and no longer the one to reopen
        l.long_press(id.clone());
        l.tap("Two.tsproj".into());
        assert_eq!(l.delete_prompt().unwrap().title, "Delete the Selected Projects?");
        assert!(!l.view().selecting);
        l.long_press(id);
        let ask = l.delete_prompt().unwrap();
        assert_eq!(
            (ask.title.as_str(), ask.ids.as_slice()),
            ("Delete \u{201c}Three\u{201d}?", &["Three.tsproj".to_owned()][..])
        );
        assert_eq!(ask.message, "It will be gone for good. This can't be undone.");
        assert!(l.delete_prompt().is_none());
        l.delete_items(ask.ids).unwrap();
        assert!(!names(&l).contains(&"Three".to_owned()));
        assert!(!dir.0.join("Three.tsproj").exists() && !dir.0.join(DELETED).exists());
        assert_eq!(l.reopen(), None);
        // what an earlier version kept of deleted projects goes when the library opens
        std::fs::create_dir_all(dir.0.join(DELETED)).unwrap();
        std::fs::write(dir.0.join(DELETED).join("1000 Old.tsproj"), b"x").unwrap();
        let _ = dir.library();
        assert!(!dir.0.join(DELETED).exists());
    }

    #[test]
    fn projects_made_or_opened_close_together_keep_the_order_they_came_in() {
        let dir = Scratch::new("ties");
        let l = dir.library();
        // twenty made within one second (the clock set to a second's start), in their names'
        // order: the last made first under Last Modified and Last Created, not by name
        let second = 4_000_000_000_i64;
        l.inner.lock().clock = second * 1000;
        let made: Vec<String> = (0..20).map(|i| format!("P{i:02}")).collect();
        for n in &made {
            l.create(config(n, 16, 16, 24)).unwrap();
        }
        let newest_first: Vec<String> = made.iter().rev().cloned().collect();
        assert_eq!(names(&l), newest_first);
        l.set_sort(SortOrder::LastCreated);
        assert_eq!(names(&l), newest_first);
        // opening the oldest (in the same second) takes it to the front of Last Modified only
        l.set_sort(SortOrder::LastModified);
        assert!(matches!(l.tap("P00.tsproj".into()), TapOutcome::OpenProject { .. }));
        assert_eq!(names(&l)[..3], ["P00", "P19", "P18"]);
        l.set_sort(SortOrder::LastCreated);
        assert_eq!(names(&l)[..2], ["P19", "P18"]);
        // between runs the dates are whole seconds (the settings' as a project file's): the same
        // second, so after a relaunch the names decide, as for files made in one second
        let kept: Value = serde_json::from_slice(&std::fs::read(dir.0.join(SETTINGS)).unwrap()).unwrap();
        assert_eq!(kept["opened"]["P00.tsproj"].as_i64(), Some(second));
        assert_eq!(names(&dir.library()), made);
        // made either side of a second's turn: the later first, in this run and the next
        let turn = Scratch::new("ties-turn");
        let l = turn.library();
        l.inner.lock().clock = second * 1000 + 998;
        l.create(config("A", 16, 16, 24)).unwrap();
        l.create(config("B", 16, 16, 24)).unwrap();
        let times: Vec<(i64, i64)> = l.view().items.iter().map(|i| (i.modified, i.created)).collect();
        assert_eq!(times, [((second + 1) * 1000, (second + 1) * 1000), (second * 1000 + 999, second * 1000 + 999)]);
        assert_eq!(names(&l), ["B", "A"]);
        assert_eq!(names(&turn.library()), ["B", "A"]);
        l.set_sort(SortOrder::LastCreated);
        assert_eq!(names(&l), ["B", "A"]);
        assert_eq!(names(&turn.library()), ["B", "A"]);
        // a renamed project keeps the millisecond it was made at (else E, made after D in the
        // same second, would tie with B and fall behind D)
        l.create(config("D", 16, 16, 24)).unwrap();
        l.create(config("E", 16, 16, 24)).unwrap();
        l.rename("E.tsproj".into(), "F".into()).unwrap();
        assert_eq!(names(&l), ["F", "D", "B", "A"]);
    }

    #[test]
    fn a_renamed_project_keeps_when_it_was_made_and_last_opened() {
        let dir = Scratch::new("rename-dates");
        let l = dir.library();
        // Old made (and so opened) a minute before New
        let second = 4_000_000_000_i64;
        l.inner.lock().clock = second * 1000;
        l.create(config("Old", 16, 16, 24)).unwrap();
        l.inner.lock().clock = (second + 60) * 1000;
        l.create(config("New", 16, 16, 24)).unwrap();
        let dates = |l: &ProjectLibrary, name: &str| {
            l.view().items.iter().find(|i| i.name == name).map(|i| (i.modified, i.created)).unwrap()
        };
        let old = dates(&l, "Old");
        assert_eq!(old, (second * 1000 + 1, second * 1000 + 1));
        // renamed an hour later: both dates as they were, so it stays behind New in both orders
        l.inner.lock().clock = (second + 3600) * 1000;
        let id = l.rename("Old.tsproj".into(), "Renamed".into()).unwrap();
        assert_eq!(id, "Renamed.tsproj");
        assert_eq!(dates(&l, "Renamed"), old);
        assert_eq!(names(&l), ["New", "Renamed"]);
        l.set_sort(SortOrder::LastCreated);
        assert_eq!(names(&l), ["New", "Renamed"]);
        // its file says so too, with the new name
        let said = projfile::peek(&std::fs::read(dir.0.join(&id)).unwrap()).unwrap();
        assert_eq!((said.name.as_str(), said.opened, said.created), ("Renamed", Some(second), Some(second)));
        // and the next run, from whole seconds
        let again = dir.library();
        assert_eq!(dates(&again, "Renamed"), (second * 1000, second * 1000));
        assert_eq!(names(&again), ["New", "Renamed"]);
        again.set_sort(SortOrder::LastModified);
        assert_eq!(names(&again), ["New", "Renamed"]);
        // renamed in a folder: the same
        let folder = again.add_folder().unwrap();
        again.with_inner_move(&[id], std::slice::from_ref(&folder));
        let inside = format!("{folder}/Renamed.tsproj");
        let before = again.inner.lock().settings.opened.get(&inside).copied();
        again.inner.lock().clock = (second + 7200) * 1000;
        let moved = again.rename(inside, "Again".into()).unwrap();
        assert_eq!(again.inner.lock().settings.opened.get(&moved).copied(), before);
        let said = projfile::peek(&std::fs::read(dir.0.join(&moved)).unwrap()).unwrap();
        assert_eq!((said.name.as_str(), said.opened, said.created), ("Again", Some(second), Some(second)));
    }

    #[test]
    fn the_cells_scroll_to_an_item_the_open_folder_shows() {
        let dir = Scratch::new("scroll-to");
        let l = dir.library();
        for i in 0..9 {
            l.create(config(&format!("P{i}"), 16, 16, 24)).unwrap();
        }
        let folder = l.add_folder().unwrap();
        l.set_sort(SortOrder::Name);
        // by name: P0 … P8, then the folder; portrait, two columns: P7 is on row 3 (899 to 1152)
        assert_eq!(names(&l)[7], "P7");
        assert_eq!(l.scroll_to_item("P7.tsproj".into(), 744.0, 900.0, 0.0), Some(252.0));
        assert_eq!(l.scroll_to_item("P0.tsproj".into(), 744.0, 900.0, 600.0), Some(20.0));
        assert_eq!(l.scroll_to_item("P1.tsproj".into(), 744.0, 900.0, 0.0), Some(0.0));
        // the list: row 7 of 60 (420 to 480) in an area 300 tall
        l.set_view_mode(ViewMode::List);
        assert_eq!(l.scroll_to_item("P7.tsproj".into(), 744.0, 300.0, 0.0), Some(180.0));
        l.set_view_mode(ViewMode::Grid);
        // nothing for what isn't shown: searched away, in another folder, gone
        l.set_search("P1".into());
        assert_eq!(l.scroll_to_item("P7.tsproj".into(), 744.0, 900.0, 0.0), None);
        assert_eq!(l.scroll_to_item("P1.tsproj".into(), 744.0, 900.0, 50.0), Some(0.0));
        l.set_search(String::new());
        l.tap(folder.clone());
        assert_eq!(l.scroll_to_item("P7.tsproj".into(), 744.0, 900.0, 0.0), None);
        assert_eq!(l.scroll_to_item("Nothing.tsproj".into(), 744.0, 900.0, 0.0), None);
    }

    #[test]
    fn the_former_kept_project_joins_the_library_and_damaged_files_show_as_such() {
        let dir = Scratch::new("former");
        let session = crate::Session::with_canvas(64, 48, 24);
        session.save_project(dir.0.join(FORMER_PROJECT).to_string_lossy().into_owned()).unwrap();
        std::fs::write(dir.0.join("Broken.tsproj"), b"not a project").unwrap();
        std::fs::write(dir.0.join("notes.txt"), b"not shown").unwrap();
        std::fs::write(dir.0.join("half.tsproj.saving"), b"not shown").unwrap();
        let l = dir.library();
        assert!(!dir.0.join(FORMER_PROJECT).exists());
        let reopen = l.reopen().unwrap();
        assert!(reopen.ends_with("Unnamed.tsproj"));
        let mut kinds: Vec<(ItemKind, String)> = l.view().items.iter().map(|i| (i.kind, i.name.clone())).collect();
        kinds.sort_by(|a, b| a.1.cmp(&b.1));
        assert_eq!(kinds, [(ItemKind::Damaged, "Corrupted".to_owned()), (ItemKind::Project, "Unnamed".to_owned())]);
        assert_eq!(l.tap("Broken.tsproj".into()), TapOutcome::DamagedMenu);
        assert!(l.thumbnail("Broken.tsproj".into(), 8, 8).is_none());
        // imports: a project file in the open folder, under its name; the same project again gets an
        // id of its own; what isn't a project, a brush or a font is refused
        let session = crate::Session::new();
        let bytes = std::fs::read(&reopen).unwrap();
        let first = projfile::peek(&bytes).unwrap().id;
        let made = l.import_file(Arc::clone(&session), "Walk.tsproj".into(), bytes, 1).unwrap();
        assert_eq!(made, ProjectImport::Project { id: "Unnamed 2.tsproj".into() });
        let again = projfile::peek(&std::fs::read(dir.0.join("Unnamed 2.tsproj")).unwrap()).unwrap();
        assert_ne!(again.id, first);
        assert_eq!(l.view().items[0].id, "Unnamed 2.tsproj", "an import is opened now as far as Last Modified goes");
        assert!(matches!(
            l.import_file(Arc::clone(&session), "x.tsproj".into(), b"nope".to_vec(), 1),
            Err(FileError::NotAProject { .. })
        ));
        assert!(l.import_file(Arc::clone(&session), "x.tsbrush".into(), b"nope".to_vec(), 1).is_err());
        assert!(l.import_file(Arc::clone(&session), "x.ttf".into(), b"nope".to_vec(), 1).is_err());
        // a palette (opened with the app from another, or shared to it) becomes the current one
        assert!(l.import_file(Arc::clone(&session), "x.palette".into(), b"nope".to_vec(), 1).is_err());
        let palette = session.palette_file(0).unwrap();
        let before = session.palette_file_name(0);
        assert_eq!(
            l.import_file(Arc::clone(&session), "Shared.palette".into(), palette, 1).unwrap(),
            ProjectImport::Palette
        );
        assert_eq!(session.palette_file_name(0), before, "the copy on top, named as shared");
        assert!(l.import_file(Arc::clone(&session), "x.png".into(), vec![0x89, b'P', b'N', b'G'], 1).is_err());
        assert!(matches!(
            l.import_file(session, "x.psd".into(), b"8BPS".to_vec(), 1),
            Err(FileError::NotAProject { .. })
        ));
        assert_eq!(
            projects_import_endings(),
            [
                "tsproj",
                "tsbrush",
                "tsbrushes",
                "abr",
                "brush",
                "brushset",
                "kpp",
                "bundle",
                "gbr",
                "gih",
                "vbr",
                "sut",
                "sutg",
                "palette",
                "otf",
                "ttf",
                "ttc",
                "psd",
                "psb",
                "zip"
            ]
        );
        // damaged settings read as the defaults
        std::fs::write(dir.0.join(SETTINGS), b"{broken").unwrap();
        assert_eq!(dir.library().view().sort, SortOrder::LastModified);
    }

    /// A PSD 6 x 4 of one layer "Red" (a block at 1, 1) over its paper, its flattened picture
    /// kept or not.
    fn psd(flattened: bool) -> Vec<u8> {
        use tooncraft_engine::export::psd::{PsdFile, PsdKind, PsdLayer, PsdTimeline, psd_file};
        let mut red = tooncraft_engine::raster::Raster::new(6, 4);
        red.paste(1, 1, 2, 2, &[255, 0, 0, 255].repeat(4));
        let layer = |name, kind| PsdLayer {
            name,
            kind,
            opacity: 1.0,
            visible: true,
            blend: Some(tooncraft_engine::brush::BlendMode::Normal),
            clipped: false,
            alpha_locked: false,
            timing: None,
        };
        let layers = [layer("Red", PsdKind::Pixels(&red)), layer("Background", PsdKind::Solid([255; 3]))];
        let composite = vec![255u8; 6 * 4 * 4];
        psd_file(&PsdFile {
            width: 6,
            height: 4,
            app: "Test",
            layers: &layers,
            composite: flattened.then_some(composite.as_slice()),
            timeline: PsdTimeline::Still,
            linked: &[],
        })
    }

    #[test]
    fn a_psd_becomes_a_project_at_the_top_opened_when_it_was_the_only_file() {
        let dir = Scratch::new("psd");
        let l = dir.library();
        let session = crate::Session::new();
        // with a folder open, the project still goes to the top
        let folder = l.add_folder().unwrap();
        assert_eq!(l.tap(folder.clone()), TapOutcome::OpenedFolder);
        let made = l.import_file(Arc::clone(&session), "Poster.psd".into(), psd(true), 1).unwrap();
        let path = dir.0.join("Poster.tsproj");
        assert_eq!(
            made,
            ProjectImport::Psd {
                id: "Poster.tsproj".into(),
                path: Some(path.to_string_lossy().into_owned()),
                note: None
            }
        );
        assert!(l.view().items.is_empty(), "nothing went into the open folder");
        l.settled();
        assert_eq!(l.reopen().as_deref(), Some(path.to_string_lossy().as_ref()));
        let opened = projfile::read(&std::fs::read(&path).unwrap()).unwrap();
        let p = &opened.project;
        assert_eq!((p.name.as_str(), p.width, p.height, p.scenes[0].fps), ("Poster", 6, 4, 24));
        let names: Vec<&str> = p.scenes[0].layers[0].drawings[0].layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Red", "Background"]);
        // one of several files: made, not opened; Single Image of a file with no flattened picture:
        // its layers, and the note
        session.with(|st| st.prefs.set(crate::settings::Pref::PsdMode, 1.0));
        let made = l.import_file(Arc::clone(&session), "Layers.psd".into(), psd(false), 2).unwrap();
        assert_eq!(
            made,
            ProjectImport::Psd {
                id: "Layers.tsproj".into(),
                path: None,
                note: Some(crate::psd_import::NO_FLATTENED_PICTURE.to_owned())
            }
        );
        // Single Image of one with its picture: one layer named after the file
        l.import_file(Arc::clone(&session), "Flat.psd".into(), psd(true), 2).unwrap();
        let flat = projfile::read(&std::fs::read(dir.0.join("Flat.tsproj")).unwrap()).unwrap();
        let names: Vec<&str> =
            flat.project.scenes[0].layers[0].drawings[0].layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Flat"]);
        // a CMYK file is refused with why
        let mut cmyk = psd(true);
        cmyk[25] = 4;
        let Err(FileError::NotAProject { reason }) = l.import_file(session, "Print.psd".into(), cmyk, 1) else {
            panic!()
        };
        assert_eq!(reason, "only RGB PSDs can be imported");
    }

    #[test]
    fn a_psd_projects_smart_objects_and_their_folder_last_through_clean_up() {
        use tooncraft_engine::export::psd_frame::{PsdSettings, PsdSource, frame_psd};
        use tooncraft_engine::export::render::{self, Resampling};
        // a scene showing a symbol, as a PSD (the symbol a smart object)
        let mut p = Project::new("t", 20, 10, 24);
        let mut clip = p.scenes[0].clone();
        clip.layers[0].drawings[0].layers[0].pixels.paste(2, 2, 3, 2, &[255, 0, 0, 255].repeat(6));
        p.symbol_from_rows(&mut clip, (20, 10), &[0], None, 1).unwrap();
        let shown = p.with_symbols_at(&clip, 1, (20, 10));
        let composite = render::frame(&shown, &p.file, 1, (20, 10), 20, 10, Resampling::Standard, 2048);
        let src = PsdSource { ids: &p.file, symbols: &p.symbols, pictures: &p.waiting_pictures() };
        let bytes = frame_psd(&clip, src, 1, (20, 10), PsdSettings::default(), &composite, "Test", 2048).unwrap();
        let dir = Scratch::new("psd-cleanup");
        let l = dir.library();
        let session = crate::Session::new();
        let made = l.import_file(Arc::clone(&session), "Smart.psd".into(), bytes, 1).unwrap();
        let ProjectImport::Psd { path: Some(path), .. } = made else { panic!("{made:?}") };
        session.open_project(path.clone()).unwrap();
        // nothing the project names is left out, and the clip and its folder stay
        assert_eq!(session.clean_up().unwrap(), 0);
        session.close_project().unwrap();
        let opened = projfile::read(&std::fs::read(&path).unwrap()).unwrap();
        let q = &opened.project;
        assert_eq!(q.symbols.len(), 1);
        assert_eq!((q.folders.len(), q.folders[0].name.as_str()), (1, "Smart"));
        let symbol = q.scenes[0].layers[0].drawings[0].layers.iter().find_map(|l| l.symbol.as_ref()).unwrap();
        assert_eq!(symbol.clip, q.symbols[0].clip.id);
    }

    #[test]
    fn dragging_projects_onto_a_folder_moves_them_in_and_onto_a_project_makes_a_folder() {
        let dir = Scratch::new("drag");
        let l = dir.library();
        for name in ["One", "Two", "Three", "Four"] {
            l.create(config(name, 32, 32, 24)).unwrap();
        }
        let shots = l.rename(l.add_folder().unwrap(), "Shots".into()).unwrap();
        // a long press starts a drag of the held cell; select mode ends while it lasts
        assert!(l.drag_start("One.tsproj".into(), 0.0));
        assert!(!l.view().selecting);
        assert_eq!(l.dragging(), ["One.tsproj"]);
        assert!(l.drag_over(DropTarget::Item { id: shots.clone() }, 0.1).is_some());
        assert_eq!(l.drag_drop(DropTarget::Item { id: shots.clone() }).unwrap(), DropOutcome::Moved);
        assert!(dir.0.join("Shots").join("One.tsproj").is_file() && !dir.0.join("One.tsproj").exists());
        let v = l.view();
        assert!(!v.selecting && l.dragging().is_empty());
        assert_eq!(v.items.iter().find(|i| i.id == shots).unwrap().detail, "1 item");
        // two checked, dragged onto a third: a new folder holding the three, to be named
        l.long_press("Two.tsproj".into());
        l.tap("Three.tsproj".into());
        assert!(l.drag_start("Two.tsproj".into(), 0.0));
        assert_eq!(l.dragging(), ["Two.tsproj", "Three.tsproj"]);
        let made = l.drag_drop(DropTarget::Item { id: "Four.tsproj".into() }).unwrap();
        assert_eq!(made, DropOutcome::NewFolder { id: "Unnamed".into() });
        let mut inside: Vec<String> = std::fs::read_dir(dir.0.join("Unnamed"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        inside.sort();
        assert_eq!(inside, ["Four.tsproj", "Three.tsproj", "Two.tsproj"]);
        // a folder among the dragged onto a project: they go to the open folder (here already), so
        // the drag is called off: select mode comes back with what was checked
        l.create(config("Five", 32, 32, 24)).unwrap();
        l.long_press("Shots".into());
        assert!(l.drag_start("Shots".into(), 0.0));
        assert_eq!(l.drag_drop(DropTarget::Item { id: "Five.tsproj".into() }).unwrap(), DropOutcome::Nothing);
        assert!(dir.0.join("Shots").is_dir());
        let v = l.view();
        assert!(v.selecting && v.items.iter().any(|i| i.id == "Shots" && i.selected));
        assert!(l.drag_start("Shots".into(), 0.0));
        l.drag_cancel();
        assert!(l.view().selecting);
        // a folder onto itself, or into a folder it holds: refused
        std::fs::create_dir_all(dir.0.join("Shots").join("Inner")).unwrap();
        assert!(l.drag_start("Shots".into(), 0.0));
        assert_eq!(l.drag_drop(DropTarget::Item { id: "Shots".into() }).unwrap(), DropOutcome::Nothing);
        l.set_selecting(false);
        assert!(l.drag_start("Shots".into(), 0.0));
        assert_eq!(l.with_inner_move(&["Shots".into()], &["Shots".into(), "Inner".into()]), 0);
        l.drag_cancel();
        // moved beside a project of the same file name: it gets its own
        std::fs::copy(dir.0.join("Five.tsproj"), dir.0.join("Unnamed").join("Five.tsproj")).unwrap();
        assert!(l.drag_start("Five.tsproj".into(), 0.0));
        assert_eq!(l.drag_drop(DropTarget::Item { id: "Unnamed".into() }).unwrap(), DropOutcome::Moved);
        assert!(dir.0.join("Unnamed").join("Five 2.tsproj").is_file());
    }

    #[test]
    fn resting_a_drag_on_a_folder_opens_it_and_on_the_title_leaves_it() {
        let dir = Scratch::new("hover");
        let l = dir.library();
        let path = l.create(config("Walk", 32, 32, 24)).unwrap();
        let shots = l.rename(l.add_folder().unwrap(), "Shots".into()).unwrap();
        assert!(l.drag_start("Walk.tsproj".into(), 10.0));
        let over = DropTarget::Item { id: shots.clone() };
        // full opacity for a second, then flickering every 0.15 s, opened at 1.8 s
        let v = l.drag_over(over.clone(), 10.0).unwrap();
        assert_eq!((v.target.as_deref(), v.target_alpha), (Some("Shots"), 1.0));
        assert!((v.due.unwrap() - 1.0).abs() < 1e-9);
        let alpha = |t: f64| l.drag_over(over.clone(), 10.0 + t).unwrap().target_alpha;
        assert_eq!((alpha(0.5), alpha(1.01), alpha(1.16), alpha(1.31), alpha(1.46)), (1.0, 0.5, 1.0, 0.5, 1.0));
        let v = l.drag_over(over.clone(), 11.62).unwrap();
        assert!(v.due.unwrap() > 0.0 && v.due.unwrap() <= 0.15 + 1e-9);
        assert_eq!(l.view().title, "Projects");
        let v = l.drag_over(over.clone(), 11.8).unwrap();
        assert_eq!((v.target, v.due), (None, None));
        assert_eq!(l.view().title, "Shots");
        // dropped on the ground inside: it moves in, and the project to reopen follows
        assert_eq!(l.drag_drop(DropTarget::Ground).unwrap(), DropOutcome::Moved);
        assert_eq!(names(&l), ["Walk"]);
        l.settled();
        assert_eq!(dir.library().reopen(), Some(dir.0.join("Shots").join("Walk.tsproj").to_string_lossy().into()));
        assert!(!Path::new(&path).exists());
        // the title held 1.8 s leaves the folder; dropped there, it comes back out
        assert!(l.drag_start("Shots/Walk.tsproj".into(), 0.0));
        assert!(l.drag_over(DropTarget::Back, 0.0).unwrap().due.is_some());
        l.drag_over(DropTarget::Back, 1.0);
        assert_eq!(l.view().title, "Shots");
        l.drag_over(DropTarget::Back, 1.8);
        assert_eq!(l.view().title, "Projects");
        // at the top the title does nothing
        assert_eq!(l.drag_over(DropTarget::Back, 2.0).unwrap().due, None);
        assert_eq!(l.drag_drop(DropTarget::Ground).unwrap(), DropOutcome::Moved);
        assert!(dir.0.join("Walk.tsproj").is_file());
        // a dragged folder isn't one to rest on
        assert!(l.drag_start("Shots".into(), 0.0));
        let v = l.drag_over(DropTarget::Item { id: "Shots".into() }, 5.0).unwrap();
        assert_eq!((v.target, v.due), (None, None));
        l.drag_cancel();
        assert!(l.drag_over(DropTarget::Ground, 6.0).is_none());
    }

    #[test]
    fn the_demo_project_is_there_until_it_is_deleted() {
        let dir = Scratch::fresh("demo");
        let l = dir.library();
        let v = l.view();
        assert_eq!(v.items.len(), 1);
        let demo = &v.items[0];
        assert_eq!(
            (demo.kind, demo.name.as_str(), demo.detail.as_str()),
            (ItemKind::Project, crate::demo::NAME, "1920 x 1080px 24fps")
        );
        assert!(l.thumbnail(demo.id.clone(), 64, 36).is_some());
        // it says it was last opened long ago: anything opened since comes first
        l.create(config("Mine", 32, 32, 24)).unwrap();
        assert_eq!(names(&l), ["Mine", crate::demo::NAME]);
        // it opens like any other
        assert!(matches!(l.tap(demo.id.clone()), TapOutcome::OpenProject { .. }));
        // moved into a folder and renamed, it is still there: not put in again
        let folder = l.add_folder().unwrap();
        assert!(l.drag_start(demo.id.clone(), 0.0));
        l.drag_drop(DropTarget::Item { id: folder.clone() }).unwrap();
        let inside = format!("{folder}/{}", demo.id);
        let renamed = l.rename(inside, "Ball".into()).unwrap();
        assert_eq!(dir.library().view().items.len(), 2);
        // gone from outside the app: back at the next launch
        std::fs::remove_file(dir.0.join(&renamed)).unwrap();
        assert!(names(&dir.library()).contains(&crate::demo::NAME.to_owned()));
        // deleted from the screen: it doesn't come back
        let l = dir.library();
        let id = l.view().items.iter().find(|i| i.name == crate::demo::NAME).unwrap().id.clone();
        l.long_press(id);
        let ask = l.delete_prompt().unwrap();
        l.delete_items(ask.ids).unwrap();
        assert!(!names(&dir.library()).contains(&crate::demo::NAME.to_owned()));
        // a library from before the demo gets it too (beside what it holds)
        let old = Scratch::fresh("demo-old");
        std::fs::write(old.0.join(SETTINGS), br#"{"v": 1, "sort": "name"}"#).unwrap();
        std::fs::create_dir_all(old.0.join("Mine")).unwrap();
        assert_eq!(names(&old.library()), [crate::demo::NAME, "Mine"]);
    }

    #[test]
    fn a_drag_finds_what_it_is_over() {
        let dir = Scratch::new("target");
        let l = dir.library();
        l.create(config("Walk", 32, 32, 24)).unwrap();
        let folder = l.rename(l.add_folder().unwrap(), "Shots".into()).unwrap();
        l.set_sort(SortOrder::Name);
        // Shots, then Walk: two cells of 332 from x 30 and 382, 20 under the area's top
        let at = |x: f32, y: f32| l.drop_target(744.0, 900.0, x, y, 0.0);
        assert_eq!(at(30.0 + 166.0, 20.0 + 126.0), DropTarget::Item { id: folder.clone() });
        // a folder's edge is the ground; a project's is the project
        assert_eq!(at(30.0 + 20.0, 20.0 + 126.0), DropTarget::Ground);
        assert_eq!(at(382.0 + 20.0, 20.0 + 126.0), DropTarget::Item { id: "Walk.tsproj".into() });
        assert_eq!(at(372.0, 100.0), DropTarget::Ground);
        // scrolled 200: the same point finds the next row (none here)
        assert_eq!(l.drop_target(744.0, 900.0, 196.0, 146.0, 200.0), DropTarget::Ground);
        // above the area: nothing at the top; inside a folder, its title
        assert_eq!(at(100.0, -81.5), DropTarget::Nowhere);
        l.tap(folder);
        assert_eq!(at(100.0, -81.5), DropTarget::Back);
        assert_eq!(at(100.0, -20.0), DropTarget::Nowhere);
        assert_eq!(at(100.0, 950.0), DropTarget::Nowhere);
    }

    #[test]
    fn the_search_ignores_case_but_not_accents() {
        let dir = Scratch::new("accents");
        let l = dir.library();
        l.create(config("Café Scène", 32, 32, 24)).unwrap();
        l.create(config("Other", 32, 32, 24)).unwrap();
        l.set_search("CAFÉ".into());
        assert_eq!(names(&l), ["Café Scène"]);
        l.set_search("scène".into());
        assert_eq!(names(&l), ["Café Scène"]);
        // accents count
        l.set_search("cafe".into());
        assert!(names(&l).is_empty());
    }

    #[test]
    fn ids_never_lead_out_of_the_library() {
        assert!(parts("a/b.tsproj").is_some());
        for bad in ["", "../x", "a/../b", "a//b", ".library", "a/.deleted", "c:/x", "a\\b"] {
            assert!(parts(bad).is_none(), "{bad}");
        }
        let px = cover(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255], 2, 2);
        assert_eq!(px.len(), 16);
        assert_eq!(&px[..4], &[255, 0, 0, 255]);
        assert_eq!(cover(0, 0, &[], 3, 3), vec![0; 36]);
    }
}
