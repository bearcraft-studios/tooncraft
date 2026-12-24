//! The Library sheet: the project's own animation clips (the symbol clips, never its scenes), as
//! a grid or a list like the projects screen's, searched and sorted. A tap puts the clip in as a
//! symbol (a new row named after it, holding one drawing that shows it once, centred on the canvas
//! and shrunk to fit) and the sheet closes; select mode's bar inserts, opens (Edit), renames,
//! duplicates and deletes them; "+" › Create Animation Clip makes a new empty clip and opens it.
//!
//! Opening a clip from the Library is no undo step; the breadcrumb leads back to where the editor
//! was, with nothing drawn behind it. Renaming a clip is no undo step either; the rest are one each.
//! The Videos and Audio Clips tabs list the project's videos and sounds (an icon each; a video's size and
//! rate under its name): a tap puts a video's clip in as a symbol, a sound on a new sound row from the
//! current frame; select mode inserts, renames and deletes them (never copies them).
//!
//! Folders: one tree for all three tabs. The sheet shows what the open folder holds (a tap on a
//! folder opens it, its name with the back chevron leads out); the header's add folder button
//! makes "Unnamed" there; a folder's name is edited in place (an undo step, kept as typed); select
//! mode duplicates folders whole and deletes them with everything in them. A cell dragged onto a
//! folder goes into it, onto a clip makes a new folder holding both, onto the cells' ground goes
//! into the open folder; held over a folder (or the back button) for 1.8 seconds, it opens it
//! (goes back), the target flickering for the last 0.8.

use tooncraft_engine::clips::{InsertAt, insert_target};
use tooncraft_engine::folders::{FolderItem, NEW_FOLDER_NAME};
use tooncraft_engine::project::{Id, Project};
use tooncraft_engine::projfile::Kind;

use super::{Editor, open_clip};
use crate::Thumbnail;
use crate::editor::Step;
use crate::library::{ProjectConfig, SortOrder, UNNAMED, ViewMode, folder_detail};

/// How long a dragged cell rests on a folder (or the back button) before it opens it (goes back);
/// from when, the target flickering; and how fast.
pub const HOVER_OPEN: f64 = 1.8;
pub const FLICKER_FROM: f64 = 1.0;
pub const FLICKER_STEP: f64 = 0.15;

/// What the sheet says when a folder was copied without its videos and sounds.
pub const FOLDER_COPY_NOTICE: &str = "Videos and sounds can't be duplicated: the folder was copied without them.";

/// What a cell of the Library shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LibraryItemKind {
    Clip,
    Folder,
    /// A video (the Videos tab) or a sound (Audio Clips): an icon for its picture.
    Video,
    Sound,
}

/// What a dragged cell is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LibraryDropTarget {
    /// A cell, a folder's or a clip's.
    Item { id: u64 },
    /// The open folder's name with its back chevron.
    Back,
    /// The cells' ground, away from any cell.
    Grid,
    /// Anything else.
    Outside,
}

/// The Library's tabs, in their order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum LibraryTab {
    #[default]
    AnimationClips,
    Videos,
    AudioClips,
}

impl LibraryTab {
    pub const ALL: [LibraryTab; 3] = [LibraryTab::AnimationClips, LibraryTab::Videos, LibraryTab::AudioClips];

    pub fn label(self) -> &'static str {
        match self {
            LibraryTab::AnimationClips => "Animation Clips",
            LibraryTab::Videos => "Videos",
            LibraryTab::AudioClips => "Audio Clips",
        }
    }
}

/// The orders the Library's view popover offers.
pub const LIBRARY_SORTS: [SortOrder; 3] = [SortOrder::Name, SortOrder::LastModified, SortOrder::Kind];

/// Select mode's bar, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ClipAction {
    Insert,
    Edit,
    Rename,
    Export,
    Duplicate,
    Delete,
}

impl ClipAction {
    pub const ALL: [ClipAction; 6] = [
        ClipAction::Insert,
        ClipAction::Edit,
        ClipAction::Rename,
        ClipAction::Export,
        ClipAction::Duplicate,
        ClipAction::Delete,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ClipAction::Insert => "Insert",
            ClipAction::Edit => "Edit",
            ClipAction::Rename => "Rename",
            ClipAction::Export => "Export",
            ClipAction::Duplicate => "Duplicate",
            ClipAction::Delete => "Delete",
        }
    }
}

/// One of select mode's bar buttons: whether it shows and whether it can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ClipActionState {
    pub action: ClipAction,
    pub shown: bool,
    pub enabled: bool,
}

/// One cell of the Library.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ClipLibraryItem {
    /// The clip's or folder's id.
    pub id: u64,
    pub kind: LibraryItemKind,
    pub name: String,
    /// The line under the name: "1920 x 1080px 24fps", "3 items".
    pub detail: String,
    /// A clip's canvas, for the thumbnail's shape (none for a folder).
    pub width: u32,
    pub height: u32,
    pub selected: bool,
    /// Changes whenever its picture does.
    pub version: u64,
}

/// Everything the Library sheet shows.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ClipLibraryView {
    /// "Library", or the open folder's name (shown with the back chevron).
    pub title: String,
    pub in_folder: bool,
    pub tab: LibraryTab,
    pub selecting: bool,
    pub search: String,
    pub sort: SortOrder,
    pub view: ViewMode,
    pub items: Vec<ClipLibraryItem>,
    /// Select mode's bar.
    pub actions: Vec<ClipActionState>,
    /// The cells being dragged (the first under the pointer); the cell a drop there would land
    /// on, or the back button; and how opaque that target shows (it flickers before opening).
    pub dragging: Vec<u64>,
    pub drop_target: Option<u64>,
    pub drop_back: bool,
    pub drop_alpha: f32,
    /// A message to show (and dismiss).
    pub notice: Option<String>,
}

/// A drag of cells under way.
#[derive(Clone, Debug)]
pub(crate) struct Drag {
    items: Vec<Id>,
    over: LibraryDropTarget,
    since: f64,
    alpha: f32,
}

/// What the Library keeps while the editor is open: its tab (kept between openings), for one
/// opening its select mode, what is checked and the search; its order and view.
#[derive(Clone, Debug)]
pub(crate) struct LibraryState {
    pub tab: LibraryTab,
    pub selecting: bool,
    /// The clips checked, in the order they were.
    pub checked: Vec<Id>,
    pub search: String,
    pub sort: SortOrder,
    pub view: ViewMode,
    /// Settings: a one-frame clip goes into the current drawing (else a new row).
    pub into_drawing: bool,
    /// The folders opened, outermost first (the last is the open one while it is there).
    pub open: Vec<Id>,
    pub drag: Option<Drag>,
    pub notice: Option<String>,
    /// Export was asked for.
    pub export: Option<LibraryExport>,
}

/// What the Library's Export hands the Export page: the clip it opens on (none: the open clip) and
/// what was checked (clips, videos and sounds, folders), which the Project tab writes as a project
/// of its own with what it needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LibraryExport {
    pub clip: Option<Id>,
    pub picked: Vec<FolderItem>,
}

impl Default for LibraryState {
    fn default() -> LibraryState {
        LibraryState {
            tab: LibraryTab::AnimationClips,
            selecting: false,
            checked: Vec::new(),
            search: String::new(),
            sort: SortOrder::LastModified,
            view: ViewMode::Grid,
            into_drawing: false,
            open: Vec::new(),
            drag: None,
            notice: None,
            export: None,
        }
    }
}

/// `text` folded for the search: lower case, the common accented letters as their plain ones.
fn folded(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' => 'u',
            'ý' | 'ÿ' => 'y',
            'š' | 'ś' => 's',
            'ž' | 'ź' | 'ż' => 'z',
            other => other,
        })
        .collect()
}

/// Whether `name` is found by the search `text`: it holds it, in any case and with or without
/// accents (an empty search finds everything).
fn found(name: &str, text: &str) -> bool {
    let text = text.trim();
    text.is_empty() || folded(name).contains(&folded(text))
}

impl Editor {
    /// The Library opens: out of select mode, nothing checked, no search; on the tab it was left on.
    pub fn open_clip_library(&mut self) {
        let st = &mut self.clip_library;
        st.selecting = false;
        st.checked.clear();
        st.search.clear();
        st.drag = None;
        st.notice = None;
        self.changed();
    }

    /// What `id` names in the Library: a folder, a symbol clip, or a video or sound (as folders
    /// hold them, by their file names).
    pub(super) fn library_item(&self, id: Id) -> Option<FolderItem> {
        if self.project.folder(id).is_some() {
            Some(FolderItem::Folder(id))
        } else if self.project.symbol(id).is_some() {
            Some(FolderItem::Clip(id))
        } else if self.project.video(id).is_some() || self.library_sounds().any(|s| s.id == id) {
            Some(FolderItem::Kept(self.project.file.uuid(Kind::Object, id)))
        } else {
            None
        }
    }

    /// The video (on the Videos tab) or sound (on Audio Clips) file name `uuid` names: its id,
    /// name and when it was made (its place among them).
    fn media_named(&self, uuid: &str) -> Option<(Id, String, i64)> {
        let named = |id: Id| self.project.file.uuid(Kind::Object, id) == uuid;
        match self.clip_library.tab {
            LibraryTab::Videos => self
                .library_videos()
                .enumerate()
                .find(|(_, v)| named(v.id))
                .map(|(i, v)| (v.id, v.name.clone(), i as i64)),
            LibraryTab::AudioClips => self
                .library_sounds()
                .enumerate()
                .find(|(_, s)| named(s.id))
                .map(|(i, s)| (s.id, s.name.clone(), i as i64)),
            LibraryTab::AnimationClips => None,
        }
    }

    /// The videos or sounds of the tab no folder holds, as folders would hold them.
    fn loose_media(&self) -> Vec<FolderItem> {
        let ids: Vec<Id> = match self.clip_library.tab {
            LibraryTab::Videos => self.library_videos().map(|v| v.id).collect(),
            LibraryTab::AudioClips => self.library_sounds().map(|s| s.id).collect(),
            LibraryTab::AnimationClips => Vec::new(),
        };
        ids.into_iter()
            .map(|id| FolderItem::Kept(self.project.file.uuid(Kind::Object, id)))
            .filter(|item| self.project.parent_folder(item).is_none())
            .collect()
    }

    /// Project `read` (from a project file: see `media_import`) taken into the open project whole
    /// (see [`tooncraft_engine::merge`]), its folders and loose items into the Library's open
    /// folder: one undo step. What came in. The thumbnails its file came with go to the next save
    /// (see [`Editor::thumbnails_given`]).
    pub(crate) fn import_project(&mut self, read: Project) -> tooncraft_engine::merge::Merged {
        let (into, now) = (self.open_folder(), crate::unix_now_ms());
        let mut merged = tooncraft_engine::merge::Merged::default();
        let mut given = tooncraft_engine::projfile::Thumbnails::default();
        self.step(Step::Import, |e| {
            let from = read.file.clone();
            let (m, ids) = e.project.merge_mapped(read, into, now);
            merged = m;
            given = tooncraft_engine::projfile::Thumbnails::merged(&from, &ids, &e.project);
            true
        });
        self.thumbnails_given.extend(given);
        self.forget_symbol_pictures();
        merged
    }

    /// The folder open in the Library: the last one opened, while it is there (else the root).
    pub(crate) fn open_folder(&self) -> Option<Id> {
        self.clip_library.open.last().copied().filter(|f| self.project.folder(*f).is_some())
    }

    /// What the open folder holds that the tab lists (every folder; clips on Animation Clips), in
    /// its order (searched): by name; by kind, folders first; by date, folders first, the latest
    /// changed first, then the clips, the newest made first (the project keeps no dates of change
    /// for its clips).
    fn listed_items(&self) -> Vec<FolderItem> {
        let st = &self.clip_library;
        let clips_tab = st.tab == LibraryTab::AnimationClips;
        let made = |id: Id| self.project.symbols.iter().position(|s| s.clip.id == id).unwrap_or(0);
        let open = self.open_folder();
        let mut listed = self.project.folder_items(open);
        if open.is_none() {
            listed.extend(self.loose_media());
        }
        let mut items: Vec<(usize, FolderItem, String, i64)> = listed
            .into_iter()
            .enumerate()
            .filter_map(|(i, item)| {
                let (name, date) = match &item {
                    FolderItem::Folder(f) => {
                        let f = self.project.folder(*f)?;
                        (f.name.clone(), f.modified)
                    }
                    FolderItem::Clip(c) if clips_tab => (self.project.symbol(*c)?.clip.name.clone(), made(*c) as i64),
                    FolderItem::Kept(u) => {
                        let (_, name, at) = self.media_named(u)?;
                        (name, at)
                    }
                    FolderItem::Clip(_) => return None,
                };
                found(&name, &st.search).then(|| (i, item, folded(&name), date))
            })
            .collect();
        let not_folder = |a: &FolderItem| !matches!(a, FolderItem::Folder(_));
        match st.sort {
            SortOrder::LastModified | SortOrder::LastCreated => {
                items.sort_by(|a, b| not_folder(&a.1).cmp(&not_folder(&b.1)).then(b.3.cmp(&a.3)).then(a.0.cmp(&b.0)))
            }
            SortOrder::Name => items.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(&b.0))),
            SortOrder::Kind => {
                items.sort_by(|a, b| not_folder(&a.1).cmp(&not_folder(&b.1)).then(a.2.cmp(&b.2)).then(a.0.cmp(&b.0)))
            }
        }
        items.into_iter().map(|(_, item, _, _)| item).collect()
    }

    /// The Library as it shows now.
    pub fn clip_library(&self) -> ClipLibraryView {
        let st = &self.clip_library;
        let items = self
            .listed_items()
            .into_iter()
            .filter_map(|item| match item {
                FolderItem::Folder(f) => self.project.folder(f).map(|folder| ClipLibraryItem {
                    id: f,
                    kind: LibraryItemKind::Folder,
                    name: folder.name.clone(),
                    detail: folder_detail(self.project.folder_items(Some(f)).len()),
                    width: 0,
                    height: 0,
                    selected: st.checked.contains(&f),
                    version: self.revision,
                }),
                FolderItem::Clip(c) => self.project.symbol(c).map(|s| ClipLibraryItem {
                    id: c,
                    kind: LibraryItemKind::Clip,
                    name: s.clip.name.clone(),
                    detail: format!("{} x {}px {}fps", s.width, s.height, s.clip.fps),
                    width: s.width,
                    height: s.height,
                    selected: st.checked.contains(&c),
                    version: self.clip_version(c),
                }),
                FolderItem::Kept(u) => self.media_named(&u).map(|(id, name, _)| {
                    let video = self.project.video(id);
                    ClipLibraryItem {
                        id,
                        kind: if video.is_some() { LibraryItemKind::Video } else { LibraryItemKind::Sound },
                        name,
                        detail: video.map(tooncraft_engine::video::Video::info).unwrap_or_default(),
                        width: video.map_or(0, |v| v.width),
                        height: video.map_or(0, |v| v.height),
                        selected: st.checked.contains(&id),
                        version: self.revision,
                    }
                }),
            })
            .collect();
        let open = self.open_folder();
        let drag = st.drag.as_ref();
        ClipLibraryView {
            title: open.and_then(|f| self.project.folder(f)).map_or_else(|| "Library".to_owned(), |f| f.name.clone()),
            in_folder: open.is_some(),
            tab: st.tab,
            selecting: st.selecting,
            search: st.search.clone(),
            sort: st.sort,
            view: st.view,
            items,
            actions: self.clip_actions(),
            dragging: drag.map(|d| d.items.clone()).unwrap_or_default(),
            drop_target: drag.and_then(|d| match d.over {
                LibraryDropTarget::Item { id } if self.drop_accepted(d, id) => Some(id),
                _ => None,
            }),
            drop_back: drag.is_some_and(|d| d.over == LibraryDropTarget::Back && open.is_some()),
            drop_alpha: drag.map_or(1.0, |d| d.alpha),
            notice: st.notice.clone(),
        }
    }

    /// Select mode's bar: Insert, Edit (on the Animation Clips tab) and Rename want one clip
    /// checked, Export, Duplicate and Delete one or more clips or folders.
    fn clip_actions(&self) -> Vec<ClipActionState> {
        let st = &self.clip_library;
        let checked: Vec<FolderItem> = st.checked.iter().filter_map(|id| self.library_item(*id)).collect();
        let one_clip = matches!(checked.as_slice(), [FolderItem::Clip(_)]);
        // a video or a sound: put in and renamed, never copied
        let one = one_clip || matches!(checked.as_slice(), [FolderItem::Kept(_)]);
        let copied = checked.iter().any(|c| !matches!(c, FolderItem::Kept(_)));
        ClipAction::ALL
            .iter()
            .map(|&action| ClipActionState {
                action,
                shown: action != ClipAction::Edit || st.tab == LibraryTab::AnimationClips,
                enabled: match action {
                    ClipAction::Edit => one_clip,
                    ClipAction::Insert | ClipAction::Rename => one,
                    ClipAction::Duplicate => copied,
                    ClipAction::Delete => !checked.is_empty(),
                    ClipAction::Export => !checked.is_empty(),
                },
            })
            .collect()
    }

    /// The tab the Library was left on.
    pub fn library_tab(&self) -> LibraryTab {
        self.clip_library.tab
    }

    /// The Library's order.
    pub fn library_sort(&self) -> SortOrder {
        self.clip_library.sort
    }

    pub fn set_library_tab(&mut self, tab: LibraryTab) {
        if self.clip_library.tab != tab {
            self.clip_library.tab = tab;
            self.clip_library.checked.clear();
            self.changed();
        }
    }

    pub fn set_library_search(&mut self, text: &str) {
        if self.clip_library.search != text {
            text.clone_into(&mut self.clip_library.search);
            self.changed();
        }
    }

    pub fn set_library_sort(&mut self, sort: SortOrder) {
        if self.clip_library.sort != sort && LIBRARY_SORTS.contains(&sort) {
            self.clip_library.sort = sort;
            self.changed();
        }
    }

    pub fn set_library_view(&mut self, view: ViewMode) {
        if self.clip_library.view != view {
            self.clip_library.view = view;
            self.changed();
        }
    }

    /// Select (on) or Done (off).
    pub fn set_library_selecting(&mut self, on: bool) {
        let st = &mut self.clip_library;
        st.selecting = on;
        st.checked.clear();
        self.changed();
    }

    /// Settings › Import's Insert Images Into Existing Drawing.
    pub fn set_library_insert(&mut self, into_drawing: bool) {
        self.clip_library.into_drawing = into_drawing;
    }

    /// A tap on cell `id`: in select mode it is checked or unchecked (false); else a folder opens
    /// (false), a clip goes in as a symbol and the Library is to close (true).
    pub fn library_tap(&mut self, id: Id) -> bool {
        if self.clip_library.selecting {
            let checked = &mut self.clip_library.checked;
            match checked.iter().position(|c| *c == id) {
                Some(i) => {
                    checked.remove(i);
                }
                None => checked.push(id),
            }
            self.changed();
            return false;
        }
        if self.project.folder(id).is_some() {
            self.open_library_folder(id, true);
            return false;
        }
        self.insert_item(id)
    }

    /// Clip, video or sound `id` put into the open clip.
    pub(super) fn insert_item(&mut self, id: Id) -> bool {
        if self.project.video(id).is_some() {
            self.insert_video(id)
        } else if self.project.symbol(id).is_some() {
            self.insert_clip(id)
        } else {
            self.insert_sound(id)
        }
    }

    /// Folder `id` opened (one already on the way there: back to it), the search cleared, and
    /// with `fresh` nothing checked.
    fn open_library_folder(&mut self, id: Id, fresh: bool) {
        let st = &mut self.clip_library;
        match st.open.iter().position(|f| *f == id) {
            Some(i) => st.open.truncate(i + 1),
            None => st.open.push(id),
        }
        st.search.clear();
        if fresh {
            st.checked.clear();
        }
        self.changed();
    }

    /// The open folder's name tapped: out to the folder holding it (or the root). Whether one
    /// was open.
    pub fn library_back(&mut self) -> bool {
        let Some(open) = self.open_folder() else {
            self.clip_library.open.clear();
            return false;
        };
        let parent = self.project.parent_folder(&FolderItem::Folder(open));
        let st = &mut self.clip_library;
        match parent.and_then(|p| st.open.iter().position(|f| *f == p)) {
            Some(i) => st.open.truncate(i + 1),
            None => {
                st.open.clear();
                st.open.extend(parent);
            }
        }
        st.search.clear();
        self.changed();
        true
    }

    /// The header's add folder button: a new folder "Unnamed" in the open folder (one undo step),
    /// whose name the interface then edits. Its id.
    pub fn add_library_folder(&mut self) -> Option<Id> {
        let (open, now) = (self.open_folder(), crate::unix_now_ms());
        let mut made = None;
        self.step(Step::NewFolder, |e| {
            made = Some(e.project.new_folder(NEW_FOLDER_NAME, open, now));
            true
        });
        made
    }

    /// The message shown was dismissed.
    pub fn dismiss_library_notice(&mut self) {
        if self.clip_library.notice.take().is_some() {
            self.changed();
        }
    }

    /// Whether the cells `drag` carries can be dropped on cell `id`: a folder not among them, or a
    /// clip not among them when no folder is.
    fn drop_accepted(&self, drag: &Drag, id: Id) -> bool {
        if drag.items.contains(&id) {
            return false;
        }
        match self.library_item(id) {
            Some(FolderItem::Folder(_)) => true,
            Some(FolderItem::Clip(_)) => !drag.items.iter().any(|i| self.project.folder(*i).is_some()),
            _ => false,
        }
    }

    /// A drag of cell `id` begins: with it, every cell checked if it is.
    pub fn library_drag_start(&mut self, id: Id) {
        if self.library_item(id).is_none() {
            return;
        }
        let st = &self.clip_library;
        let items: Vec<Id> = if st.checked.contains(&id) {
            st.checked.iter().copied().filter(|c| self.library_item(*c).is_some()).collect()
        } else {
            vec![id]
        };
        self.clip_library.drag = Some(Drag { items, over: LibraryDropTarget::Outside, since: 0.0, alpha: 1.0 });
        self.changed();
    }

    /// The dragged cells are over `target` at `now` (seconds, any clock): resting on a folder (or
    /// the back button) for 1.8 seconds opens it (goes back), flickering over the last 0.8.
    pub fn library_drag_over(&mut self, target: LibraryDropTarget, now: f64) {
        let Some(mut drag) = self.clip_library.drag.take() else { return };
        let before = (drag.over, drag.alpha);
        if drag.over != target {
            drag.over = target;
            drag.since = now;
        }
        let waits = match target {
            LibraryDropTarget::Item { id } => self.project.folder(id).is_some() && !drag.items.contains(&id),
            LibraryDropTarget::Back => self.open_folder().is_some(),
            _ => false,
        };
        let elapsed = now - drag.since;
        drag.alpha = 1.0;
        if waits && elapsed >= HOVER_OPEN {
            match target {
                LibraryDropTarget::Item { id } => self.open_library_folder(id, false),
                _ => {
                    self.library_back();
                }
            }
            // what lies under the pointer now is told next
            drag.over = LibraryDropTarget::Outside;
            drag.since = now;
        } else if waits && elapsed >= FLICKER_FROM {
            let step = ((elapsed - FLICKER_FROM) / FLICKER_STEP).floor() as i64;
            drag.alpha = if step % 2 == 0 { 0.5 } else { 1.0 };
        }
        if (drag.over, drag.alpha) != before {
            self.changed();
        }
        self.clip_library.drag = Some(drag);
    }

    /// The dragged cells let go over `target`: onto a folder they go into it, onto a clip a new
    /// folder "Unnamed" in the open folder takes them and it (two undo steps; its id is handed
    /// back for its name to be edited), onto the cells' ground they go into the open folder. A
    /// drop that moved something leaves select mode.
    pub fn library_drop(&mut self, target: LibraryDropTarget) -> Option<Id> {
        let drag = self.clip_library.drag.take()?;
        self.changed();
        let items: Vec<FolderItem> = drag.items.iter().filter_map(|id| self.library_item(*id)).collect();
        let (open, now) = (self.open_folder(), crate::unix_now_ms());
        let mut made = None;
        let moved = match target {
            LibraryDropTarget::Item { id } if self.drop_accepted(&drag, id) => match self.library_item(id) {
                Some(FolderItem::Folder(f)) => {
                    self.step(Step::LibraryMoved, |e| e.project.move_to_folder(&items, Some(f), now))
                }
                Some(FolderItem::Clip(c)) => {
                    self.step(Step::NewFolder, |e| {
                        made = Some(e.project.new_folder(NEW_FOLDER_NAME, open, now));
                        true
                    });
                    let mut all = items.clone();
                    all.push(FolderItem::Clip(c));
                    made.is_some_and(|f| {
                        self.step(Step::LibraryMoved, |e| e.project.move_to_folder(&all, Some(f), now))
                    })
                }
                _ => false,
            },
            LibraryDropTarget::Grid => self.step(Step::LibraryMoved, |e| e.project.move_to_folder(&items, open, now)),
            _ => false,
        };
        if moved {
            self.clip_library.selecting = false;
            self.clip_library.checked.clear();
        }
        made
    }

    /// The drag called off.
    pub fn library_drag_cancel(&mut self) {
        if self.clip_library.drag.take().is_some() {
            self.changed();
        }
    }

    /// A long press on clip `id`: select mode, with it checked.
    pub fn library_long_press(&mut self, id: Id) {
        let st = &mut self.clip_library;
        st.selecting = true;
        if !st.checked.contains(&id) {
            st.checked.push(id);
        }
        self.changed();
    }

    /// The one clip checked, if exactly one cell is and it is a clip.
    pub fn library_checked_one(&self) -> Option<Id> {
        match self.clip_library.checked.as_slice() {
            [id] => Some(*id).filter(|id| {
                self.project.symbol(*id).is_some() || matches!(self.library_item(*id), Some(FolderItem::Kept(_)))
            }),
            _ => None,
        }
    }

    /// One of select mode's bar buttons, on the clips checked; true when the Library is to close
    /// (Insert, Edit, Export: the Export page then opens on the one animation clip checked, else
    /// on the open clip). Each leaves select mode; after Rename the interface edits the clip's name
    /// in place.
    pub fn library_action(&mut self, action: ClipAction) -> bool {
        let enabled = self.clip_actions().iter().any(|a| a.action == action && a.shown && a.enabled);
        if !enabled {
            return false;
        }
        let one = self.library_checked_one();
        let checked = std::mem::take(&mut self.clip_library.checked);
        self.clip_library.selecting = false;
        self.changed();
        match action {
            ClipAction::Insert => one.is_some_and(|id| self.insert_item(id)),
            ClipAction::Edit => one.is_some_and(|id| self.edit_library_clip(id)),
            ClipAction::Duplicate => {
                self.duplicate_items(&checked);
                false
            }
            ClipAction::Delete => {
                self.delete_items(&checked);
                false
            }
            ClipAction::Export => {
                let picked = checked.iter().filter_map(|id| self.library_item(*id)).collect();
                let clip = one.filter(|id| self.project.symbol(*id).is_some());
                self.clip_library.export = Some(LibraryExport { clip, picked });
                true
            }
            ClipAction::Rename => false,
        }
    }

    /// The Export the Library asked for, taken.
    pub fn take_library_export(&mut self) -> Option<LibraryExport> {
        self.clip_library.export.take()
    }

    /// Clip `id` put into the open clip as a symbol: a new row named after it right above the
    /// selected row (or into a top-level group selected), holding one drawing from the current
    /// frame that shows it once, centred on the canvas and shrunk to fit; the row is selected. A
    /// one-frame clip with Settings' Insert Images Into Existing Drawing goes on top of the current
    /// drawing instead. One undo step.
    pub fn insert_clip(&mut self, id: Id) -> bool {
        self.insert_clip_placed(id, false)
    }

    /// Picture clip `id`, just taken in, put into the open clip as [`Editor::insert_clip`] puts
    /// clips in, but centred and fitted by the whole picture, its see-through parts too: what
    /// it holds keeps its place in it. One undo step.
    pub(crate) fn insert_picture_clip(&mut self, id: Id) -> bool {
        self.insert_clip_placed(id, true)
    }

    fn insert_clip_placed(&mut self, id: Id, whole_canvas: bool) -> bool {
        let Some(n) = self.project.symbol(id).map(|s| s.clip.length()) else { return false };
        if n <= 1 && self.clip_library.into_drawing {
            return self.insert_clip_into_drawing(id, whole_canvas);
        }
        self.step(Step::SymbolInserted, |e| {
            let canvas = e.canvas_size();
            let (scene, open, frame) = (e.scene, e.open_symbol(), e.frame);
            let Some(mut clip) = e.clip().cloned() else { return false };
            let at = InsertAt {
                selected: (e.layer < clip.layers.len()).then_some(e.layer),
                frame,
                first_frame: e.first_frame_start,
                drawing_length: e.drawing_length,
                whole_canvas,
            };
            let Some(place) = e.project.insert_symbol_row(&mut clip, canvas, id, at) else { return false };
            e.project.show_row_symbols(&mut clip, place, frame, canvas);
            let Some(slot) = open_clip(&mut e.project, scene, open) else { return false };
            *slot = clip;
            e.layer = place;
            e.drawing_layer = 0;
            e.clear_secondary_in_step();
            true
        })
    }

    /// Clip `id` on top of the current drawing's layers (a new row first when the selected one
    /// can't take it, a new drawing on an empty frame), chosen.
    fn insert_clip_into_drawing(&mut self, id: Id, whole_canvas: bool) -> bool {
        self.step(Step::SymbolInserted, |e| {
            let canvas = e.canvas_size();
            let usable = e.clip().and_then(|c| c.layers.get(e.layer)).is_some_and(|r| r.holds_drawings() && !r.locked);
            if !usable {
                let name = {
                    let Some(clip) = e.clip() else { return false };
                    Project::free_name("Layer", clip.layers.iter().map(|l| l.name.as_str()))
                };
                let mut row = e.project.new_animation_layer(&name);
                row.drawings.clear();
                let at = e.layer;
                let Some(clip) = e.clip_mut() else { return false };
                let (place, depth) = super::groups::place_new(&clip.layers, at);
                row.depth = depth;
                clip.layers.insert(place.min(clip.layers.len()), row);
                e.layer = place;
            }
            if e.current_drawing_index().is_none() {
                let (k, frame) = (e.layer, e.frame);
                let mut drawing = e.project.new_drawing(frame, e.drawing_length.max(1));
                drawing.layers.clear();
                if !e.add_on_row(k, drawing) {
                    return false;
                }
            }
            let Some(target) = e.clip().map(|c| insert_target(c, canvas, e.frame)) else { return false };
            let Some(layer) = e.project.placed_symbol_layer(id, target, whole_canvas) else { return false };
            let Some(d) = e.current_drawing_mut() else { return false };
            d.layers.insert(0, layer);
            e.drawing_layer = 0;
            e.clear_secondary_in_step();
            true
        })
    }

    /// Clip `id` opened to edit in place of the one open (Edit), at its first frame, with nothing
    /// drawn behind it; the breadcrumb leads back. No undo step.
    pub fn edit_library_clip(&mut self, id: Id) -> bool {
        if self.project.symbol(id).is_none() {
            return false;
        }
        self.finish_in_hand();
        self.player.pause();
        // a clip open further out: back to it
        if let Some(i) = self.entered.iter().position(|e| e.clip == id) {
            while self.entered.len() > i + 1 {
                self.leave_symbol();
            }
            self.opened_clip(1);
            return true;
        }
        self.entered.push(super::symbols::Entered {
            clip: id,
            parent_frame: self.frame,
            parent_view: self.view,
            parent_fitted: self.fitted,
            parent_layer: self.layer,
            parent_drawing_layer: self.selected_drawing_layer(),
            through: None,
            alone: false,
        });
        self.opened_clip(1);
        true
    }

    /// What the New Animation Clip sheet starts with: "Unnamed", the open clip's canvas, rate and
    /// workflow.
    pub fn animation_clip_config(&self) -> ProjectConfig {
        let (width, height) = self.canvas_size();
        let fps = self.clip().map_or(tooncraft_engine::project::DEFAULT_FPS, |c| c.fps);
        ProjectConfig { name: UNNAMED.to_owned(), width, height, fps, keyframing: self.keyframing }
    }

    /// The New Animation Clip sheet's Create: a new empty clip (a white paper, one row "Layer 1")
    /// of the size and rate asked for, on the Animation Clips tab, opened to edit. One undo step.
    pub fn create_animation_clip(&mut self, config: &ProjectConfig) -> bool {
        let config = crate::library::checked_project_config(config.clone());
        let (open, now) = (self.open_folder(), crate::unix_now_ms());
        let mut made = None;
        let done = self.step(Step::NewClip, |e| {
            let id = e.project.new_clip(&config.name, (config.width, config.height), config.fps);
            e.project.move_to_folder(&[FolderItem::Clip(id)], open, now);
            // its own as the form's workflow makes a clip's
            let own = tooncraft_engine::projfile::SceneView::for_workflow(config.fps, config.keyframing);
            e.symbol_views.push((id, own));
            made = Some(id);
            true
        });
        self.clip_library.tab = LibraryTab::AnimationClips;
        done && made.is_some_and(|id| self.edit_library_clip(id))
    }

    /// Clip `id` renamed `name` (an empty name keeps the old one), no undo step; or folder `id`,
    /// as typed (empty too), one undo step.
    pub fn rename_clip(&mut self, id: Id, name: &str) -> bool {
        if self.project.folder(id).is_some() {
            return self.step(Step::ClipRenamed, |e| e.project.rename_folder(id, name));
        }
        if self.project.video(id).is_some() {
            return self.rename_video(id, name);
        }
        if self.library_sounds().any(|s| s.id == id) {
            return self.rename_sound(id, name);
        }
        let name = name.trim();
        let Some(s) = self.project.symbol_mut(id).filter(|_| !name.is_empty()) else { return false };
        if s.clip.name == name {
            return false;
        }
        name.clone_into(&mut s.clip.name);
        self.changed();
        true
    }

    /// Copies of the clips and folders `ids` ("<name> Copy", each clip right after its own, in
    /// its folder; each folder beside its own, with copies of what it holds but videos and
    /// sounds, which a notice then tells of). One undo step.
    fn duplicate_items(&mut self, ids: &[Id]) -> bool {
        let now = crate::unix_now_ms();
        let mut skipped = false;
        let done = self.step(Step::LibraryDuplicated, |e| {
            let mut any = false;
            for &id in ids {
                match e.library_item(id) {
                    Some(FolderItem::Folder(f)) => {
                        if let Some((_, left_out)) = e.project.duplicate_folder(f, now) {
                            any = true;
                            skipped |= left_out;
                        }
                    }
                    Some(FolderItem::Clip(c)) => {
                        if let Some(copy) = e.project.duplicate_symbol(c) {
                            e.project.file_beside(c, copy, now);
                            any = true;
                        }
                    }
                    _ => {}
                }
            }
            any
        });
        if skipped {
            self.clip_library.notice = Some(FOLDER_COPY_NOTICE.to_owned());
            self.changed();
        }
        done
    }

    /// The clips and folders `ids` taken out of the project, no questions asked, folders with
    /// every folder and clip in them (videos and sounds in them stay, at the root); symbol layers
    /// showing a clip deleted show nothing. A clip open closes: the first scene opens. One undo
    /// step.
    fn delete_items(&mut self, ids: &[Id]) -> bool {
        // videos and sounds: their own step
        let media: Vec<Id> =
            ids.iter().copied().filter(|id| matches!(self.library_item(*id), Some(FolderItem::Kept(_)))).collect();
        if !media.is_empty() {
            self.delete_media(&media);
        }
        let now = crate::unix_now_ms();
        let mut clips: Vec<Id> = Vec::new();
        let mut folders: Vec<Id> = Vec::new();
        for &id in ids {
            match self.library_item(id) {
                Some(FolderItem::Folder(f)) => {
                    folders.push(f);
                    for item in self.project.folder_contents(f) {
                        if let FolderItem::Clip(c) = item
                            && self.project.symbol(c).is_some()
                            && !clips.contains(&c)
                        {
                            clips.push(c);
                        }
                    }
                }
                Some(FolderItem::Clip(c)) if !clips.contains(&c) => clips.push(c),
                _ => {}
            }
        }
        let open_one = self.entered.iter().any(|e| clips.contains(&e.clip));
        self.step(Step::LibraryDeleted, |e| {
            let mut any = false;
            for &f in &folders {
                any |= e.project.folder(f).is_some();
                e.project.remove_folder(f, now);
            }
            for &id in &clips {
                e.project.unfile(&FolderItem::Clip(id), now);
                any |= e.project.delete_symbol(id);
            }
            if any && open_one {
                e.entered.clear();
                e.scene = 0;
                e.opened_clip(1);
            }
            any
        })
    }

    /// Changes whenever clip `id`'s picture may: whenever any symbol clip changes (one clip shows
    /// others), or the videos or the file's ids do; a stroke in a scene leaves it.
    pub(crate) fn clip_version(&self, id: Id) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (id, self.project.symbols.stamp()).hash(&mut h);
        self.project.videos.iter().map(|v| (v.id, v.bytes.len())).for_each(|v| v.hash(&mut h));
        self.project.file.project.hash(&mut h);
        h.finish()
    }

    /// Clip `id`'s picture cut to fill `width` × `height` pixels (premultiplied RGBA).
    pub fn clip_thumbnail(&self, id: Id, width: u32, height: u32) -> Option<Thumbnail> {
        let (w, h) = (width.clamp(1, 2048), height.clamp(1, 2048));
        let (sw, sh, rgba) = tooncraft_engine::projfile::symbol_thumbnail(&self.project, id)?;
        Some(Thumbnail { width: w, height: h, pixels: crate::library::cover(sw, sh, &rgba, w, h) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Viewport;

    /// An editor on a 40 × 20 scene at 24 fps whose four-frame drawing (a red block) was made
    /// "Symbol 1" by Create Symbol, then a row "Layer 2" added above it (selected).
    fn editor() -> Editor {
        let mut p = Project::new("t", 40, 20, 24);
        let d = &mut p.scenes[0].layers[0].drawings[0];
        d.length = 4;
        d.layers[0].pixels.paste(10, 5, 4, 4, &[255, 0, 0, 255].repeat(16));
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        let id = e.current_drawing_id().unwrap();
        assert!(e.create_symbol_from_drawing(0, id));
        assert!(e.add_layer());
        e
    }

    fn names(e: &Editor) -> Vec<String> {
        e.clip().unwrap().layers.iter().map(|r| r.name.clone()).collect()
    }

    #[test]
    fn the_library_lists_clips_not_scenes_searched_and_sorted() {
        let mut e = editor();
        assert!(e.create_animation_clip(&ProjectConfig { name: "Walk".into(), ..e.animation_clip_config() }));
        let walk = e.open_symbol().unwrap();
        assert!(e.leave_symbol());
        let listed = |e: &Editor| e.clip_library().items.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
        // newest first by default
        assert_eq!(listed(&e), ["Walk", "Symbol 1"]);
        e.set_library_sort(SortOrder::Name);
        assert_eq!(listed(&e), ["Symbol 1", "Walk"]);
        // by name and searched without regard to case or accents
        assert!(e.rename_clip(walk, "Ébauche"));
        assert_eq!(listed(&e), ["Ébauche", "Symbol 1"]);
        e.set_library_search("EBAU");
        assert_eq!(listed(&e), ["Ébauche"]);
        e.set_library_search("sym");
        assert_eq!(listed(&e), ["Symbol 1"]);
        assert_eq!(e.clip_library().items[0].detail, "40 x 20px 24fps");
        e.set_library_tab(LibraryTab::Videos);
        assert!(e.clip_library().items.is_empty());
        // the tab stays; the rest starts over on opening
        e.open_clip_library();
        let v = e.clip_library();
        assert_eq!((v.tab, v.search.as_str(), v.selecting), (LibraryTab::Videos, "", false));
    }

    #[test]
    fn a_tap_puts_the_clip_in_as_a_row_above_the_selected_one_in_one_undo_step() {
        let mut e = editor();
        let id = e.project.symbols[0].clip.id;
        assert_eq!(names(&e), ["Layer 2", "Layer 1"]);
        e.select_layer(1);
        e.go_to_frame(3);
        assert!(e.library_tap(id));
        assert_eq!(names(&e), ["Layer 2", "Symbol 1", "Layer 1"]);
        assert_eq!(e.selected_layer(), 1);
        let row = &e.clip().unwrap().layers[1];
        // four frames from the current frame
        assert_eq!((row.drawings[0].start, row.drawings[0].length), (3, 4));
        let layers = e.drawing_layers();
        assert_eq!((layers.len(), layers[0].name.as_str(), layers[0].symbol), (1, "Layer 1", true));
        assert!(e.undo());
        assert_eq!(names(&e), ["Layer 2", "Layer 1"]);
    }

    #[test]
    fn with_the_import_setting_a_one_frame_clip_goes_on_top_of_the_current_drawing() {
        let mut e = editor();
        assert!(e.create_animation_clip(&e.animation_clip_config()));
        let fresh = e.open_symbol().unwrap();
        assert!(e.leave_symbol());
        e.set_library_insert(true);
        e.select_layer(1);
        assert!(e.insert_clip(fresh));
        assert_eq!(names(&e), ["Layer 2", "Layer 1"]);
        let layers = e.drawing_layers();
        assert_eq!(layers.len(), 2);
        assert!(layers[0].symbol && layers[0].selected);
        // a clip of more frames still makes a row
        let walk = e.project.symbols[0].clip.id;
        assert!(e.insert_clip(walk));
        assert_eq!(names(&e), ["Layer 2", "Symbol 1", "Layer 1"]);
    }

    #[test]
    fn select_mode_checks_clips_and_its_bar_duplicates_renames_edits_and_deletes() {
        let mut e = editor();
        let id = e.project.symbols[0].clip.id;
        let enabled = |e: &Editor, a: ClipAction| e.clip_library().actions.iter().any(|s| s.action == a && s.enabled);
        e.set_library_selecting(true);
        assert!(!enabled(&e, ClipAction::Insert) && !enabled(&e, ClipAction::Delete));
        assert!(!e.library_tap(id));
        assert!(e.clip_library().items[0].selected);
        assert!(enabled(&e, ClipAction::Insert) && enabled(&e, ClipAction::Edit) && enabled(&e, ClipAction::Export));
        // Export closes the Library for the Export page, on the clip checked
        assert!(e.library_action(ClipAction::Export));
        let asked = e.take_library_export().unwrap();
        assert_eq!((asked.clip, asked.picked), (Some(id), vec![FolderItem::Clip(id)]));
        assert_eq!(e.take_library_export(), None);
        assert!(!e.clip_library().selecting);
        e.library_long_press(id);
        assert!(!e.library_action(ClipAction::Duplicate));
        let listed: Vec<String> = e.project.symbols.iter().map(|s| s.clip.name.clone()).collect();
        assert_eq!(listed, ["Symbol 1", "Symbol 1 Copy"]);
        assert!(!e.clip_library().selecting);
        // renaming is no undo step
        assert!(e.rename_clip(id, "Walk"));
        assert!(!e.rename_clip(id, "  "));
        assert_eq!(e.project.symbol(id).unwrap().clip.name, "Walk");
        // Edit opens it with the breadcrumb back and nothing behind
        e.library_long_press(id);
        assert!(e.library_action(ClipAction::Edit));
        assert_eq!(e.open_symbol(), Some(id));
        let path = e.symbol_path().unwrap();
        assert_eq!((path.parent.as_str(), path.current.as_str()), ("Scene 1", "Walk"));
        let _ = e.render_frame();
        assert!(e.symbol_context_picture().is_none());
        // deleting the open clip goes back to the first scene; its symbol layer stays
        e.library_long_press(id);
        assert!(!e.library_action(ClipAction::Delete));
        assert!(e.open_symbol().is_none() && e.project.symbol(id).is_none());
        assert!(e.clip().unwrap().layers[1].drawings[0].layers[0].is_symbol());
        assert!(e.undo());
        assert!(e.project.symbol(id).is_some());
    }

    #[test]
    fn create_animation_clip_makes_an_empty_clip_and_opens_it_and_back_returns() {
        let mut e = editor();
        e.go_to_frame(2);
        let config = e.animation_clip_config();
        assert_eq!((config.name.as_str(), config.width, config.height, config.fps), ("Unnamed", 40, 20, 24));
        assert!(e.create_animation_clip(&ProjectConfig { width: 64, height: 32, fps: 12, ..config }));
        assert_eq!(e.canvas_size(), (64, 32));
        assert_eq!(names(&e), ["Layer 1"]);
        assert!(e.clip().unwrap().layers[0].drawings.is_empty());
        assert_eq!(e.symbol_path().map(|p| p.current), Some("Unnamed".to_owned()));
        assert!(e.leave_symbol());
        assert!(e.open_symbol().is_none());
        assert_eq!(e.frame(), 2);
        assert_eq!(e.project.symbols.len(), 2);
        assert!(e.undo());
        assert_eq!(e.project.symbols.len(), 1);
    }

    /// A new clip made in the Library and opened to edit shows its paper (white, on its page), as
    /// a scene's does: it is opened on its own, not entered through a symbol with the clips round
    /// it drawn faintly behind (only then is a paper without Include in Symbols left out). Its
    /// strokes show on it.
    #[test]
    fn a_new_clip_opened_from_the_library_shows_its_paper() {
        let mut e = editor();
        // a phone upright
        e.set_viewport(Viewport { width: 411.0, height: 914.0, density: 2.625, insets: [0.0, 24.0, 0.0, 48.0] });
        let config = ProjectConfig { width: 1920, height: 1080, fps: 24, ..e.animation_clip_config() };
        assert!(e.create_animation_clip(&config));
        let clip = e.clip().unwrap();
        assert!(clip.background_visible && !clip.background_in_symbols && !clip.background_infinite);
        assert!(clip.layers[0].drawings.is_empty());
        let f = e.render_frame();
        assert_eq!((f.canvas, f.paper, f.paper_infinite), ((1920, 1080), Some([1.0, 1.0, 1.0]), false));
        // the paper at the canvas's middle, the surround off it
        let v = e.view().to_screen();
        let middle = e.sample(v.apply(tooncraft_engine::geom::Vec2::new(960.0, 540.0))).unwrap();
        assert_eq!([middle.r, middle.g, middle.b], [1.0, 1.0, 1.0]);
        // entered through a symbol layer, the clips round it drawn behind: left out unless included
        let mut p = Project::new("t", 40, 20, 24);
        p.scenes[0].layers[0].drawings[0].layers[0].pixels.paste(10, 5, 4, 4, &[255, 0, 0, 255].repeat(16));
        let mut e = Editor::new(p);
        e.set_viewport(Viewport { width: 300.0, height: 200.0, density: 1.0, insets: [0.0; 4] });
        let id = e.current_drawing_id().unwrap();
        assert!(e.create_symbol_from_drawing(0, id));
        assert!(e.edit_clip(0));
        assert!(e.context_behind());
        assert_eq!(e.render_frame().paper, None);
        // with the context off in Settings, nothing is drawn behind: shown as on its own
        e.set_symbol_context(false, 0.5);
        assert!(e.render_frame().paper.is_some());
    }

    fn listed(e: &Editor) -> Vec<(String, LibraryItemKind)> {
        e.clip_library().items.iter().map(|i| (i.name.clone(), i.kind)).collect()
    }

    fn named(items: &[(&str, LibraryItemKind)]) -> Vec<(String, LibraryItemKind)> {
        items.iter().map(|(n, k)| ((*n).to_owned(), *k)).collect()
    }

    const FOLDER: LibraryItemKind = LibraryItemKind::Folder;
    const CLIP: LibraryItemKind = LibraryItemKind::Clip;

    #[test]
    fn a_new_folder_opens_lists_what_it_holds_and_leads_back() {
        let mut e = editor();
        let sym = e.project.symbols[0].clip.id;
        let f = e.add_library_folder().unwrap();
        let v = e.clip_library();
        assert_eq!((v.title.as_str(), v.in_folder), ("Library", false));
        assert_eq!(listed(&e), named(&[("Unnamed", FOLDER), ("Symbol 1", CLIP)]));
        assert_eq!(v.items[0].detail, "0 items");
        // one undo step
        assert!(e.undo());
        assert!(e.project.folders.is_empty());
        assert!(e.redo());
        // the clip dragged onto it goes in
        e.library_drag_start(sym);
        e.library_drag_over(LibraryDropTarget::Item { id: f }, 10.0);
        assert_eq!(e.clip_library().drop_target, Some(f));
        assert_eq!(e.library_drop(LibraryDropTarget::Item { id: f }), None);
        assert_eq!(listed(&e), named(&[("Unnamed", FOLDER)]));
        assert_eq!(e.clip_library().items[0].detail, "1 item");
        // folders show on every tab
        e.set_library_tab(LibraryTab::Videos);
        assert_eq!(listed(&e), named(&[("Unnamed", FOLDER)]));
        e.set_library_tab(LibraryTab::AnimationClips);
        // a tap opens it, its name the title
        assert!(!e.library_tap(f));
        let v = e.clip_library();
        assert_eq!((v.title.as_str(), v.in_folder), ("Unnamed", true));
        assert_eq!(listed(&e), named(&[("Symbol 1", CLIP)]));
        // a clip made in it goes in it
        assert!(e.create_animation_clip(&ProjectConfig { name: "Walk".into(), ..e.animation_clip_config() }));
        assert!(e.leave_symbol());
        assert_eq!(listed(&e), named(&[("Walk", CLIP), ("Symbol 1", CLIP)]));
        // and back out
        assert!(e.library_back());
        assert!(!e.clip_library().in_folder);
        assert!(!e.library_back());
        // undone until the folder goes, the view is back at the root
        assert!(!e.library_tap(f));
        assert!(e.clip_library().in_folder);
        while !e.project.folders.is_empty() {
            assert!(e.undo());
        }
        assert!(!e.clip_library().in_folder);
    }

    #[test]
    fn a_folder_renamed_is_an_undo_step_and_keeps_its_name_as_typed() {
        let mut e = editor();
        let f = e.add_library_folder().unwrap();
        assert!(e.rename_clip(f, " Walks "));
        assert_eq!(e.project.folder(f).unwrap().name, " Walks ");
        assert!(e.rename_clip(f, ""));
        assert_eq!(e.project.folder(f).unwrap().name, "");
        assert!(!e.rename_clip(f, ""));
        assert!(e.undo());
        assert_eq!(e.project.folder(f).unwrap().name, " Walks ");
    }

    #[test]
    fn a_clip_dropped_on_a_clip_makes_a_folder_holding_both_and_resting_on_a_folder_opens_it() {
        let mut e = editor();
        let a = e.project.symbols[0].clip.id;
        assert!(e.create_animation_clip(&ProjectConfig { name: "B".into(), ..e.animation_clip_config() }));
        let b = e.open_symbol().unwrap();
        assert!(e.leave_symbol());
        e.library_long_press(a);
        e.library_drag_start(a);
        assert_eq!(e.clip_library().dragging, [a]);
        let made = e.library_drop(LibraryDropTarget::Item { id: b }).unwrap();
        assert_eq!(e.project.folder(made).unwrap().name, "Unnamed");
        assert_eq!(listed(&e), named(&[("Unnamed", FOLDER)]));
        assert_eq!(e.project.folder_items(Some(made)).len(), 2);
        assert!(!e.clip_library().selecting);
        // two undo steps: the move, then the folder
        assert!(e.undo());
        assert_eq!(e.project.folder_items(Some(made)).len(), 0);
        assert!(e.redo());
        // a new folder at the root; a clip of the first dragged out onto it
        let g = e.add_library_folder().unwrap();
        assert!(!e.library_tap(made));
        e.library_drag_start(a);
        assert!(e.library_back());
        e.library_drag_over(LibraryDropTarget::Item { id: g }, 0.0);
        e.library_drag_over(LibraryDropTarget::Item { id: g }, 0.9);
        assert_eq!(e.clip_library().drop_alpha, 1.0);
        // it flickers over the last 0.8 seconds, then opens
        e.library_drag_over(LibraryDropTarget::Item { id: g }, 1.05);
        assert_eq!(e.clip_library().drop_alpha, 0.5);
        e.library_drag_over(LibraryDropTarget::Item { id: g }, 1.2);
        assert_eq!(e.clip_library().drop_alpha, 1.0);
        assert!(!e.clip_library().in_folder);
        e.library_drag_over(LibraryDropTarget::Item { id: g }, 1.8);
        let v = e.clip_library();
        assert!(v.in_folder && v.drop_target.is_none());
        assert_eq!(e.library_drop(LibraryDropTarget::Grid), None);
        assert_eq!(e.project.folder_items(Some(g)), [FolderItem::Clip(a)]);
        // resting on the back button goes back
        e.library_drag_start(a);
        e.library_drag_over(LibraryDropTarget::Back, 5.0);
        assert!(e.clip_library().drop_back);
        e.library_drag_over(LibraryDropTarget::Back, 6.9);
        assert!(!e.clip_library().in_folder);
        e.library_drag_cancel();
        assert!(e.clip_library().dragging.is_empty());
        // a folder never drops onto a clip
        e.library_drag_start(g);
        assert_eq!(e.library_drop(LibraryDropTarget::Item { id: b }), None);
        assert_eq!(e.project.folders.len(), 2);
    }

    #[test]
    fn select_mode_deletes_folders_with_what_they_hold_and_duplicates_them_whole() {
        let mut e = editor();
        let a = e.project.symbols[0].clip.id;
        let f = e.add_library_folder().unwrap();
        e.library_drag_start(a);
        e.library_drop(LibraryDropTarget::Item { id: f });
        // Insert, Edit and Rename want one clip; a folder can be duplicated and deleted
        e.library_long_press(f);
        let enabled = |e: &Editor, a: ClipAction| e.clip_library().actions.iter().any(|s| s.action == a && s.enabled);
        assert!(!enabled(&e, ClipAction::Insert) && !enabled(&e, ClipAction::Rename));
        assert!(enabled(&e, ClipAction::Duplicate) && enabled(&e, ClipAction::Delete));
        assert!(!e.library_action(ClipAction::Duplicate));
        // by name: the copy's change may fall in the same millisecond as the original's or not
        e.set_library_sort(SortOrder::Name);
        assert_eq!(listed(&e), named(&[("Unnamed", FOLDER), ("Unnamed Copy", FOLDER)]));
        let names: Vec<&str> = e.project.symbols.iter().map(|s| s.clip.name.as_str()).collect();
        assert_eq!(names, ["Symbol 1", "Symbol 1 Copy"]);
        assert!(e.clip_library().notice.is_none());
        // deleting the copy deletes its clip too, in one step
        let copy = e.clip_library().items[1].id;
        e.library_long_press(copy);
        assert!(!e.library_action(ClipAction::Delete));
        assert_eq!(listed(&e), named(&[("Unnamed", FOLDER)]));
        assert_eq!(e.project.symbols.len(), 1);
        assert!(e.undo());
        assert_eq!((e.project.symbols.len(), e.project.folders.len()), (2, 2));
        // a folder holding a video is copied without it, and the sheet says so
        e.project.folders[0].children.push(FolderItem::Kept("VID".into()));
        e.library_long_press(f);
        e.library_action(ClipAction::Duplicate);
        assert_eq!(e.clip_library().notice.as_deref(), Some(FOLDER_COPY_NOTICE));
        e.dismiss_library_notice();
        assert!(e.clip_library().notice.is_none());
    }

    #[test]
    fn a_copy_of_a_clip_in_a_folder_stays_in_it() {
        let mut e = editor();
        let a = e.project.symbols[0].clip.id;
        let f = e.add_library_folder().unwrap();
        e.library_drag_start(a);
        e.library_drop(LibraryDropTarget::Item { id: f });
        assert!(!e.library_tap(f));
        e.library_long_press(a);
        e.library_action(ClipAction::Duplicate);
        assert_eq!(listed(&e), named(&[("Symbol 1 Copy", CLIP), ("Symbol 1", CLIP)]));
        // a clip deleted leaves its folder
        e.library_long_press(a);
        e.library_action(ClipAction::Delete);
        assert_eq!(e.project.folder_items(Some(f)).len(), 1);
    }

    #[test]
    fn folders_sort_with_the_clips() {
        let mut e = editor();
        assert!(e.create_animation_clip(&ProjectConfig { name: "Alpha".into(), ..e.animation_clip_config() }));
        assert!(e.leave_symbol());
        let f = e.add_library_folder().unwrap();
        assert!(e.rename_clip(f, "Middle"));
        // by date: folders first, then the newest clip
        assert_eq!(listed(&e), named(&[("Middle", FOLDER), ("Alpha", CLIP), ("Symbol 1", CLIP)]));
        e.set_library_sort(SortOrder::Name);
        assert_eq!(listed(&e), named(&[("Alpha", CLIP), ("Middle", FOLDER), ("Symbol 1", CLIP)]));
        e.set_library_sort(SortOrder::Kind);
        assert_eq!(listed(&e), named(&[("Middle", FOLDER), ("Alpha", CLIP), ("Symbol 1", CLIP)]));
        // the search finds folders by name
        e.set_library_search("midd");
        assert_eq!(listed(&e), named(&[("Middle", FOLDER)]));
    }

    /// Naming the project, a clip, a video or a sound is no undo step, so no step undone or done
    /// again takes the name back with it.
    #[test]
    fn names_given_stay_when_a_step_from_before_them_is_undone_and_done_again() {
        use tooncraft_engine::audio::{Sound, SoundType};
        let mut e = editor();
        let id = e.project.symbols[0].clip.id;
        let beat = e.project.new_id();
        e.project.sounds.push(Sound::new(beat, "Beat", SoundType::Wav, vec![0; 8]));
        let movie = e.project.add_video("Movie", std::sync::Arc::new(vec![1, 2, 3]), (8, 6), 12.0, 1.0).unwrap();
        assert!(e.add_layer());
        let rows = e.clip().unwrap().layers.len();
        assert!(e.rename_clip(id, "Walk"));
        assert!(e.rename_clip(beat, "Steps"));
        assert!(e.rename_clip(movie, "Street"));
        e.set_project_name("Film".to_owned());
        let names = |e: &Editor| {
            let sound = e.project.sounds.iter().find(|s| s.id == beat).unwrap().name.clone();
            let video = e.project.video(movie).unwrap().name.clone();
            [e.project.name.clone(), e.project.symbol(id).unwrap().clip.name.clone(), sound, video]
        };
        let given = ["Film", "Walk", "Steps", "Street"];
        // the row added before they were named goes, and comes back
        assert!(e.undo());
        assert_eq!((e.clip().unwrap().layers.len(), names(&e)), (rows - 1, given.map(str::to_owned)));
        assert!(e.redo());
        assert_eq!((e.clip().unwrap().layers.len(), names(&e)), (rows, given.map(str::to_owned)));
    }
}
