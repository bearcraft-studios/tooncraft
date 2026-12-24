//! The project file (`.tsproj`): a zip of stored entries holding one folder, named after the
//! project's UUID, with
//!
//! - `data`: the project (its name, canvas, scenes, the pictures' places, the editor's state),
//! - `Animations/<scene>.tsanim`: each scene's rows, drawings and layers,
//! - `Textures/<picture>`: each painted layer's picture, cropped (see `texture`),
//! - `Thumbnails/<scene>.png`: each scene's first frame, 600 pixels on its long side.
//!
//! `data` and the scenes are SQLite databases whose rows hold JSON with two-letter keys; older
//! files hold the same JSON as plain files, which we read too. We write the database form.
//!
//! What our model doesn't hold (symbols, text, paths, cameras, sound, effects, groups, keyframes
//! beyond the first, keys we don't use, other tables and files) is kept as it was read and written
//! back untouched (see `kept`); [`Opened::skipped`] says what of it isn't shown.

pub mod changes;
mod ids;
pub(crate) mod json;
mod kept;
pub mod png;
mod read;
#[doc(hidden)]
pub mod samples;
pub(crate) mod sqlite;
pub(crate) mod sqlitewrite;
mod thumbnails;
mod write;
pub mod zip;

use std::path::Path;

pub use ids::{FileIds, Kind, is_clip_name, is_plain, random_uuid};
pub use json::{date, parse_date};
pub use thumbnails::{SavedThumbnail, Thumbnails};
pub use zip::{ZipReader, ZipWriter};

use crate::onion::OnionSkin;
use crate::playback::Loop;
use crate::project::Project;

/// The project file's extension.
pub const EXTENSION: &str = "tsproj";

/// Why a project couldn't be read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Neither a project file nor a project folder.
    NotAProject(String),
    /// Made by a newer version than we read.
    Unsupported(String),
    /// A project file missing what every project has.
    Damaged(String),
    /// The system couldn't read or write a file.
    Io(String),
    /// The system had no memory for what the file holds.
    Memory(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotAProject(why) => write!(f, "not a project: {why}"),
            Error::Unsupported(why) => write!(f, "made by a newer version: {why}"),
            Error::Damaged(why) => write!(f, "damaged: {why}"),
            Error::Io(why) => write!(f, "{why}"),
            Error::Memory(why) => write!(f, "not enough memory: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// The editor's state the file keeps with the project.
#[derive(Clone, Debug, PartialEq)]
pub struct EditState {
    /// The open scene.
    pub scene: usize,
    /// The animation clip of the Library open in the editor, when the clip open isn't a scene (the
    /// file's selected clip names it): the project opens in it again, alone, and the frame, row and
    /// layer below are its own. None: the scene `scene` is open.
    pub clip: Option<crate::project::Id>,
    /// The current frame, from 1.
    pub frame: u32,
    /// The selected row, counted from the top.
    pub layer: usize,
    /// The selected layer of the current drawing, counted from the top.
    pub drawing_layer: usize,
    pub onion: OnionSkin,
    pub onion_enabled: bool,
    pub looping: Loop,
    pub magnetic: bool,
    pub keyframe_mode: bool,
    /// Effects show (the timeline's FX switch).
    pub effects_enabled: bool,
    /// The export settings the project keeps.
    pub export: ProjectExport,
    /// The rows and drawing layers selected beside the selected one (never it), and the drawings
    /// selected beside the current one (never it).
    pub secondary_rows: Vec<crate::project::Id>,
    pub secondary_layers: Vec<crate::project::Id>,
    pub secondary_drawings: Vec<crate::project::Id>,
    /// Whole minutes the project has been open in the editor since it was last backed up (the
    /// project record's `mO`; none written while 0).
    pub minutes_open: u32,
    /// What each scene keeps of its own, in the scenes' order (the open scene's as the fields above
    /// say); none read: every scene as the fields above.
    pub scene_views: Vec<SceneView>,
    /// What each symbol clip keeps of its own, by its clip's id: those opened (one never opened
    /// starts as a new scene does).
    pub symbol_views: Vec<(crate::project::Id, SceneView)>,
    /// Keyframe mode's property rows hidden (`hC`) and groups of them opened (`eC`), by the
    /// timeline row they show under: each a [`KeptTrack`].
    pub hidden_tracks: Vec<(crate::project::Id, Vec<KeptTrack>)>,
    pub open_tracks: Vec<(crate::project::Id, Vec<KeptTrack>)>,
    /// The selected layer's selected path points (`sPC`): each its run and its place there.
    pub selected_points: Vec<(usize, usize)>,
    /// The selected effect (`sE`).
    pub selected_effect: Option<crate::project::Id>,
    /// Keyframe mode's selected property rows (`sCG`) and the selected keys of each row (`sKI`): a
    /// row's keys by their places among its keys (from 0, in frame order).
    pub key_rows: Vec<KeptTrack>,
    pub key_picks: Vec<(KeptTrack, Vec<usize>)>,
}

/// A property row of keyframe mode as the file names it: whose keys (an effect's, or the layer's
/// shown under the row) and the channel, group or header (`property_group`) it is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeptTrack {
    pub owner: crate::project::Id,
    pub channel: String,
}

/// What each scene keeps of its own in the editor: whether the onion skin shows, its loop,
/// whether the timeline shows keyframes, the timeline's frame width and the height it was dragged
/// to; and what its new drawings take: the workflow it was made for (`dWf`, keyframing or
/// traditional), how many frames a new drawing lasts (`dDD`) and whether it starts on the first
/// frame rather than the current one (`nDS`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneView {
    pub onion_enabled: bool,
    pub looping: Loop,
    pub keyframe_mode: bool,
    /// Interface units.
    pub frame_width: f32,
    /// The timeline's height as dragged (interface units, `cTH`), none for its own.
    pub timeline_height: Option<f32>,
    pub keyframing: bool,
    pub drawing_length: u32,
    pub first_frame_start: bool,
}

/// The most frames a new drawing may last (Settings' Default Drawing Length).
pub const MOST_DRAWING_LENGTH: u32 = 999;

impl SceneView {
    /// A new clip's own for a project of `fps` made with the New Project form's workflow
    /// (`keyframing`): traditional drawings a frame long from the current frame, the frames 80
    /// wide; keyframing drawings five seconds long from the first frame, the frames 960 / (8.5
    /// fps) wide; the timeline frame by frame either way.
    pub fn for_workflow(fps: u32, keyframing: bool) -> SceneView {
        if !keyframing {
            return SceneView::default();
        }
        let fps = fps.max(1) as f32;
        SceneView {
            keyframing: true,
            drawing_length: ((fps * 5.0) as u32).clamp(1, MOST_DRAWING_LENGTH),
            first_frame_start: true,
            frame_width: 960.0 / (fps * 8.5),
            ..SceneView::default()
        }
    }
}

/// The timeline's frame width a new scene has (and one the file doesn't say).
pub const FRAME_WIDTH: f32 = 80.0;

impl Default for SceneView {
    fn default() -> SceneView {
        SceneView {
            onion_enabled: false,
            looping: Loop::default(),
            keyframe_mode: false,
            frame_width: FRAME_WIDTH,
            timeline_height: None,
            keyframing: false,
            drawing_length: 1,
            first_frame_start: false,
        }
    }
}

impl EditState {
    /// Scene `index`'s own: the fields above for the open one, else what was kept for it (the
    /// fields above for every scene when nothing was).
    pub fn scene_view(&self, index: usize) -> SceneView {
        let own = self.scene_views.get(index).copied();
        if index == self.scene || own.is_none() {
            return SceneView {
                onion_enabled: self.onion_enabled,
                looping: self.looping,
                keyframe_mode: self.keyframe_mode,
                ..own.unwrap_or_default()
            };
        }
        own.unwrap_or_default()
    }
}

/// The export settings a project keeps: the size (none: the clip's own, [`ProjectExport::default_size`])
/// and the clip it was set for, whether a video takes the sound and transparency, and its codec
/// (0 H.264, 1 HEVC, 2 ProRes 4444).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectExport {
    pub size: Option<(u32, u32)>,
    /// The clip the size goes with (a scene or a symbol clip): an export of another starts from
    /// that one's own.
    pub clip: Option<crate::project::Id>,
    pub audio: bool,
    pub transparency: bool,
    pub codec: u8,
}

impl Default for ProjectExport {
    fn default() -> ProjectExport {
        ProjectExport { size: None, clip: None, audio: true, transparency: false, codec: 0 }
    }
}

impl ProjectExport {
    /// The size an export of clip `clip` of `p` starts from: its camera's picture's when it has a
    /// camera, else its canvas (a symbol clip's own, a scene's the project's); the project's canvas
    /// for no clip.
    pub fn default_size(p: &Project, clip: Option<crate::project::Id>) -> (u32, u32) {
        let canvas = (p.width, p.height);
        let Some(c) = clip.and_then(|id| p.any_clip(id)) else { return canvas };
        if let Some((camera, _)) = c.camera_with(1, false) {
            return (camera.width.max(1), camera.height.max(1));
        }
        p.symbol(c.id).map_or(canvas, |s| (s.width, s.height))
    }
}

impl Default for EditState {
    fn default() -> EditState {
        EditState {
            scene: 0,
            clip: None,
            frame: 1,
            layer: 0,
            drawing_layer: 0,
            onion: OnionSkin::default(),
            onion_enabled: false,
            looping: Loop::default(),
            magnetic: true,
            keyframe_mode: false,
            effects_enabled: true,
            export: ProjectExport::default(),
            secondary_rows: Vec::new(),
            secondary_layers: Vec::new(),
            secondary_drawings: Vec::new(),
            minutes_open: 0,
            scene_views: Vec::new(),
            symbol_views: Vec::new(),
            hidden_tracks: Vec::new(),
            open_tracks: Vec::new(),
            selected_points: Vec::new(),
            selected_effect: None,
            key_rows: Vec::new(),
            key_picks: Vec::new(),
        }
    }
}

/// A project read from a file.
#[derive(Clone, Debug)]
pub struct Opened {
    pub project: Project,
    pub state: EditState,
    /// What isn't shown, or is shown otherwise than it is, in our words ("text layer", "symbol
    /// scene" …), and how many. It is kept all the same, and saved back as it was.
    pub skipped: Vec<(String, usize)>,
}

/// What the projects screen shows of a project without reading all of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    /// Its UUID.
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// When it was made and last opened, in seconds since 1970 (UTC), as far as the file says.
    pub created: Option<i64>,
    pub opened: Option<i64>,
    /// The picture of the scene standing for it, as straight RGBA with its width and height.
    pub thumbnail: Option<(u32, u32, Vec<u8>)>,
}

/// Reads a project file (a zip holding one project folder).
pub fn read(bytes: &[u8]) -> Result<Opened, Error> {
    within_memory(|| read::project(&zip_source(zip::ZipReader::new(bytes))?))
}

/// Reads the project file at `path`, a piece at a time: only what the project needs is read
/// (never the whole file at once), the memory for each piece asked for first. A refusal fails the
/// read ([`Error::Memory`]): a project is never opened with parts of it left out for want of
/// memory. What changed since the file was written whole, kept beside it (see [`changes`]), is part
/// of the project.
pub fn read_path(path: &Path) -> Result<Opened, Error> {
    changes::read_known(path).map(|read| read.opened)
}

/// Reads what the projects screen shows of the project file in `bytes`: its record and the
/// picture standing for it, nothing of its scenes.
pub fn peek(bytes: &[u8]) -> Result<Summary, Error> {
    within_memory(|| read::summary(&zip_source(zip::ZipReader::new(bytes))?))
}

/// [`peek`] at the project file at `path` (and what changed since, kept beside it), reading only the
/// pieces it needs.
pub fn peek_path(path: &Path) -> Result<Summary, Error> {
    changes::peek(path)
}

/// What `read` comes to, unless the system refused memory to it meanwhile.
fn within_memory<T>(read: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    let refused = crate::memory::refused_here();
    let out = read();
    if crate::memory::refused_here() > refused {
        return Err(Error::Memory("the project's pictures don't fit in the memory free now".into()));
    }
    out
}

/// The UUID a project file keeps its project under (its archive's top folder), as far as the file
/// still shows it: from the archive's list, or else (a damaged archive) from its first entry's own
/// header. None when neither names a plain folder.
pub fn folder_uuid(bytes: &[u8]) -> Option<String> {
    let top = |name: &str| name.split_once('/').map(|(t, _)| t).filter(|t| is_plain(t)).map(str::to_owned);
    if let Some(found) =
        zip::ZipReader::new(bytes).and_then(|zip| zip.names().filter(|n| !n.starts_with("__MACOSX/")).find_map(&top))
    {
        return Some(found);
    }
    // a local header: its mark, then the name's length at 26 and the name from 30
    if bytes.get(..4)? != b"PK\x03\x04" {
        return None;
    }
    let len = usize::from(u16::from_le_bytes([*bytes.get(26)?, *bytes.get(27)?]));
    top(std::str::from_utf8(bytes.get(30..30 + len)?).ok()?)
}

/// The project folder in an archive.
fn zip_source(zip: Option<zip::ZipReader<'_>>) -> Result<ZipSource<'_>, Error> {
    let zip = zip.ok_or_else(|| Error::NotAProject("not a zip archive".into()))?;
    // the folder holding `data`: the shallowest, other than a system's own side folders
    let folder = zip
        .names()
        .filter(|n| !n.starts_with("__MACOSX/"))
        .filter_map(|n| n.strip_suffix("data").filter(|p| p.is_empty() || p.ends_with('/')))
        .min_by_key(|p| p.matches('/').count())
        .map(str::to_owned)
        .ok_or_else(|| Error::NotAProject("no project folder in the archive".into()))?;
    Ok(ZipSource { zip, folder })
}

/// The picture standing for `project`: its first scene's first frame, fitted into the size the
/// file keeps its scenes' pictures at, as straight RGBA with its width and height.
pub fn thumbnail(project: &Project) -> Option<(u32, u32, Vec<u8>)> {
    let clip = project.scenes.first()?;
    let (w, h) = write::thumbnail_size(project.width, project.height);
    Some((w, h, write::render_frame(project, clip, clip.thumbnail_frame.max(1), w, h)))
}

/// The thumbnail of symbol clip `id` (its canvas fitted into the thumbnail's square), drawn at its
/// thumbnail frame as straight RGBA, as a project file keeps it.
pub fn symbol_thumbnail(project: &Project, id: crate::project::Id) -> Option<(u32, u32, Vec<u8>)> {
    let frame = project.symbol(id)?.clip.thumbnail_frame.max(1);
    symbol_thumbnail_at(project, id, frame)
}

/// As [`symbol_thumbnail`], the symbols' frames drawn on the way kept within `bytes` (the same
/// picture, made within less memory: each frame dropped once it is drawn into its holder).
pub fn symbol_thumbnail_within(project: &Project, id: crate::project::Id, bytes: u64) -> Option<(u32, u32, Vec<u8>)> {
    let s = project.symbol(id)?;
    let size = (s.width, s.height);
    let (w, h) = write::thumbnail_size(size.0, size.1);
    let frame = s.clip.thumbnail_frame.max(1);
    let shown = project.with_symbols_within(&s.clip, frame, size, bytes);
    Some((w, h, write::render_frame_on(&shown, &project.file, size, frame, w, h)))
}

/// As [`symbol_thumbnail`], at clip frame `frame` (from 1).
pub fn symbol_thumbnail_at(project: &Project, id: crate::project::Id, frame: u32) -> Option<(u32, u32, Vec<u8>)> {
    let s = project.symbol(id)?;
    let size = (s.width, s.height);
    let (w, h) = write::thumbnail_size(size.0, size.1);
    let frame = frame.max(1);
    let shown = project.with_symbols_at(&s.clip, frame, size);
    Some((w, h, write::render_frame_on(&shown, &project.file, size, frame, w, h)))
}

/// Symbol clip `id`'s frame `frame` (from 1) as straight RGBA, at the least size of its own shape
/// that covers `width` × `height` pixels (for a picture cut to those): a small picture costs what
/// it shows, not what the file's thumbnail size would.
pub fn symbol_thumbnail_covering(
    project: &Project,
    id: crate::project::Id,
    frame: u32,
    width: u32,
    height: u32,
) -> Option<(u32, u32, Vec<u8>)> {
    let s = project.symbol(id)?;
    let size = (s.width.max(1), s.height.max(1));
    let (want_w, want_h) = (width.clamp(1, 4096), height.clamp(1, 4096));
    let scale = (f64::from(want_w) / f64::from(size.0)).max(f64::from(want_h) / f64::from(size.1));
    let w = ((f64::from(size.0) * scale).ceil() as u32).max(want_w).min(8192);
    let h = ((f64::from(size.1) * scale).ceil() as u32).max(want_h).min(8192);
    let frame = frame.max(1);
    let shown = project.with_symbols_at(&s.clip, frame, size);
    Some((w, h, write::render_frame_on(&shown, &project.file, size, frame, w, h)))
}

/// Frame `frame` of `clip` of `project` as straight RGBA, `w` × `h` pixels (for tests).
#[cfg(test)]
pub(crate) fn write_render(project: &Project, clip: &crate::project::Clip, frame: u32, w: u32, h: u32) -> Vec<u8> {
    write::render_frame(project, clip, frame, w, h)
}

/// Reads an unpacked project folder.
pub fn read_folder(path: &Path) -> Result<Opened, Error> {
    if !path.join("data").is_file() {
        return Err(Error::NotAProject(format!("no project data in {}", path.display())));
    }
    read::project(&FolderSource { root: path.to_path_buf() })
}

/// The project file for `project` and the editor's `state`, dated `unix_seconds` (UTC).
pub fn write(project: &Project, state: &EditState, unix_seconds: i64) -> Result<Vec<u8>, Error> {
    write::project(project, state, unix_seconds)
}

pub use write::{PackedPicture, Packs};

/// Writes `project` as [`write`] does, packing again only the pictures painted since `before` was
/// made (by the last save of the same project): the rest are taken from it as they were packed,
/// and those it packs are packed side by side on several threads; and a clip's thumbnail `before`
/// holds is written again while the clip shows as it did (see [`Thumbnails`]). Also hands back
/// the packs to give the next save (every picture this one wrote anew, and no others; every
/// thumbnail it drew or took from `before`).
pub fn write_reusing(
    project: &Project,
    state: &EditState,
    unix_seconds: i64,
    before: &Packs,
) -> Result<(Vec<u8>, Packs), Error> {
    prepare(project, state, unix_seconds, before, &|_| true).map(|(file, packs)| (file.to_vec(), packs))
}

/// As [`write_reusing`], the file's parts put together and not written yet: a save writes them whole,
/// or only those that differ from the file on the disk (see [`changes`]).
///
/// `draw` is asked before each clip, told how far the clips are (0..1), whether a thumbnail may still
/// be drawn (each takes a phone up to a second): once it says no, the clips that need a new one are
/// left without ([`changes::Prepared::owed`]), for a later save to draw. The picture standing for the
/// project on the projects screen is always drawn.
pub fn prepare(
    project: &Project,
    state: &EditState,
    unix_seconds: i64,
    before: &Packs,
    draw: &dyn Fn(f32) -> bool,
) -> Result<(changes::Prepared, Packs), Error> {
    let mut packs = Packs::for_project(project, before);
    let (file, thumbnails) = write::project_with(project, state, unix_seconds, &packs, draw)?;
    // (the thumbnails this save wrote anew or took from the save before, for the next)
    packs.thumbnails = thumbnails;
    Ok((file, packs))
}

/// Writes `project` as [`write`] does but cleaned up: the files kept from the file it was read
/// from that nothing in it names any more (pictures no picture row holds, movies, sounds and clips
/// it doesn't list, and their thumbnails) are left out. Also returns their paths (for
/// [`FileIds::without_files`], so that later saves leave them out too).
pub fn write_cleaned(project: &Project, state: &EditState, unix_seconds: i64) -> Result<(Vec<u8>, Vec<String>), Error> {
    write::project_cleaned(project, state, unix_seconds)
}

/// The file name for a project called `name`: the characters a file name can't hold become `_`.
pub fn file_name(name: &str) -> String {
    let parts: Vec<&str> =
        name.split(|c: char| c.is_control() || "/\\:*?\"<>|".contains(c)).filter(|p| !p.is_empty()).collect();
    let stem = parts.join("_");
    let stem = stem.trim();
    format!("{}.{EXTENSION}", if stem.is_empty() || stem.starts_with('.') { "_" } else { stem })
}

/// Where the project's files come from: inside an archive, or a folder.
trait Source {
    /// The file at `path` (inside the project folder, `/`-separated), if there is one.
    fn file(&self, path: &str) -> Option<Vec<u8>>;

    /// Every file and folder in the project folder (folders ending in `/`), `/`-separated.
    fn list(&self) -> Vec<String>;
}

/// Whether `path` (`/`-separated) only goes down into the project folder: plain names, nothing
/// that leads out or that a file system reads otherwise.
fn is_safe_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.chars().any(|c| c.is_control() || c == '\\' || c == ':')
        })
}

/// The most files and folders listed in a project folder, and how deep.
const MOST_ENTRIES: usize = 200_000;
const MOST_DEPTH: usize = 16;

struct ZipSource<'a> {
    zip: zip::ZipReader<'a>,
    /// The project folder's path in the archive, with its `/`.
    folder: String,
}

impl Source for ZipSource<'_> {
    fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.zip.read(&format!("{}{path}", self.folder))
    }

    fn list(&self) -> Vec<String> {
        self.zip
            .names()
            .filter_map(|n| n.strip_prefix(self.folder.as_str()))
            .filter(|n| !n.is_empty())
            .take(MOST_ENTRIES)
            .map(str::to_owned)
            .collect()
    }
}

struct FolderSource {
    root: std::path::PathBuf,
}

impl Source for FolderSource {
    fn file(&self, path: &str) -> Option<Vec<u8>> {
        let mut at = self.root.clone();
        for part in path.split('/') {
            // only plain names: nothing read from the file may lead out of the folder
            if part.is_empty() || part == "." || part == ".." || part.contains('\\') || part.contains(':') {
                return None;
            }
            at.push(part);
        }
        let len = std::fs::metadata(&at).ok()?.len();
        if len > zip::MAX_ENTRY {
            return None;
        }
        std::fs::read(at).ok()
    }

    fn list(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut pending = vec![(self.root.clone(), String::new(), 0usize)];
        while let Some((dir, prefix, depth)) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                if out.len() >= MOST_ENTRIES {
                    return out;
                }
                let Ok(name) = entry.file_name().into_string() else { continue };
                // what it is itself: a link is followed nowhere
                let Ok(kind) = entry.file_type() else { continue };
                let path = format!("{prefix}{name}");
                if kind.is_dir() {
                    out.push(format!("{path}/"));
                    if depth < MOST_DEPTH {
                        pending.push((entry.path(), format!("{path}/"), depth + 1));
                    }
                } else if kind.is_file() {
                    out.push(path);
                }
            }
        }
        out.sort();
        out
    }
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod small_tests;
#[cfg(test)]
mod sound_tests;

#[cfg(test)]
mod video_tests;

#[cfg(test)]
mod paper_tests;

#[cfg(test)]
mod app_tests;

#[cfg(test)]
mod thumbnail_tests;
