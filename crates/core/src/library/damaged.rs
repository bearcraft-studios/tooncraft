//! A damaged project's popover on the projects screen: Restore from Backup, Export, Delete.
//!
//! A project file the reader refuses still names its project's UUID in its first entry (the
//! archive's top folder) unless it is damaged right at its start. Restore from Backup looks for the
//! project's folder of backups by that UUID (the folder's name ends with it in brackets), takes the
//! file there written last, and puts it in the damaged file's place (written whole, beside then
//! moved over), to open in the editor; without a backup, or when the backup isn't a project, a
//! title-only alert says so for [`NOTICE_SECONDS`]. The copy of the file kept beside it from the
//! save before counts as one more backup, and is the one put back unless a backup was saved as
//! late or later. Export hands the damaged file out as it is, after an alert; Delete asks as the
//! select bar's Delete does.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tooncraft_engine::projfile;

use super::{DeletePrompt, ExportFile, Inner, ItemKind, ProjectLibrary};
use crate::alert::Bounds;
use crate::projects::{HELP_HEADER, HELP_ROW};

/// The popover's title, its rows, and the export's alert.
pub const TITLE: &str = "Corrupted Project";
pub const RESTORE: &str = "Restore from Backup";
pub const EXPORT: &str = "Export";
pub const DELETE: &str = "Delete";
pub const EXPORT_MESSAGE: &str =
    "The project's file is shared as it is, damaged. It can help to find out what went wrong with it.";
/// The titles of the alerts after a restore that couldn't be made, and how long they stay.
pub const NO_BACKUP: &str = "No Backup Found";
pub const NOT_RESTORED: &str = "The Backup Couldn't Be Restored";
pub const NOTICE_SECONDS: f32 = 2.0;
/// The card's width (as the Help card otherwise).
pub const WIDTH: f32 = 400.0;

/// What the popover shows: its title, the damaged file's name under it, its rows, and the
/// message of the alert before Export.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DamagedMenu {
    pub title: String,
    pub description: String,
    pub rows: Vec<String>,
    pub export_message: String,
}

/// What Restore from Backup did: the restored project to open in the editor, or why not (the
/// title of an alert shown for [`damaged_notice_seconds`]).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum RestoreOutcome {
    Opened { path: String },
    Refused { title: String },
}

/// Where the popover goes on the screen: its card, drawn as the Help card is (no arrow).
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct DamagedPlace {
    pub card: Bounds,
}

/// The card's height: the title and the file's name, then the three rows with their separators.
pub fn card_height() -> f32 {
    HELP_HEADER + 1.0 + 3.0 * HELP_ROW + 2.0 + 4.0
}

#[uniffi::export]
pub fn damaged_notice_seconds() -> f32 {
    NOTICE_SECONDS
}

/// The popover on a screen `width` × `height`: in the screen's middle whatever cell opened it
/// (as measured: 400 × 256 centred both ways), as the Help card is.
#[uniffi::export]
pub fn damaged_popover_place(width: f32, height: f32) -> DamagedPlace {
    let h = card_height();
    DamagedPlace { card: Bounds { x: (width - WIDTH) / 2.0, y: (height - h) / 2.0, width: WIDTH, height: h } }
}

/// The file in project `uuid`'s folders of backups (in `backups`) written last, if there is one.
/// A project renamed between two backups has a folder under each name (the folder is named after
/// the project): the newest file of them all, whichever folder the system lists first.
fn latest_backup(backups: &Path, uuid: &str) -> Option<PathBuf> {
    let ending = format!("({uuid})");
    let ext = format!(".{}", projfile::EXTENSION);
    let mut files: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(backups)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name().to_string_lossy().ends_with(&ending))
        .filter_map(|folder| std::fs::read_dir(folder.path()).ok())
        .flat_map(|list| list.filter_map(Result::ok))
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && e.file_name().to_string_lossy().ends_with(&ext))
        .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or_else(|_| SystemTime::now()), e.path()))
        .collect();
    files.sort_by_key(|f| f.0);
    files.pop().map(|f| f.1)
}

impl Inner {
    /// Damaged project `id`'s cell, if it is one in the open folder.
    fn damaged(&mut self, id: &str) -> Option<super::LibraryItem> {
        self.items().into_iter().find(|i| i.id == id && i.kind == ItemKind::Damaged)
    }

    /// Puts the newest whole copy of damaged project `id` in its place: the copy kept beside it
    /// from the save before (see `crate::save_guard`), or its newest backup when that was saved as
    /// late or later; the file to open, or the alert's title.
    fn restore(&mut self, id: &str) -> Result<String, &'static str> {
        let path = self.path_of(id).ok_or(NO_BACKUP)?;
        // (another window has it open: its next save puts it right, and would go over this)
        let _held = crate::held::Hold::take(&path).map_err(|_| NOT_RESTORED)?;
        let damaged = std::fs::read(&path).unwrap_or_default();
        let uuid = projfile::folder_uuid(&damaged);
        // the copy kept beside the file, when it reads and is this project's (a file damaged at
        // its very start names no project: the copy beside it is taken for its own)
        let previous = crate::save_guard::previous_of(&path);
        let kept = projfile::peek_path(&previous).ok().filter(|s| uuid.as_ref().is_none_or(|u| *u == s.id));
        let backup = uuid.as_deref().and_then(|u| latest_backup(&self.backups, u));
        if kept.is_none() && backup.is_none() {
            return Err(NO_BACKUP);
        }
        // the newest backup, when it is a project, and when it was saved
        let backed = backup.and_then(|b| {
            let bytes = std::fs::read(&b).ok()?;
            let saved = projfile::peek(&bytes).ok()?.opened;
            Some((b, bytes, saved))
        });
        // the changes beside the file are to the copy kept, when the file that can't be read was put
        // together from the two as the project was left: with them it is the project as last saved,
        // newer than any backup (and they go with it again once it is in the file's place)
        let changes = projfile::changes::beside(&path);
        let last_saved =
            kept.is_some() && projfile::changes::standing_of(&previous, &changes) == projfile::changes::Standing::Goes;
        let (from, bytes) = match (kept, backed) {
            (Some(k), Some((b, bytes, saved))) if saved >= k.opened && !last_saved => (b, bytes),
            (Some(_), _) => (previous.clone(), std::fs::read(&previous).map_err(|_| NOT_RESTORED)?),
            (None, Some((b, bytes, _))) => (b, bytes),
            (None, None) => return Err(NOT_RESTORED),
        };
        // a file that names no project may have been another one than the copy beside it: it is
        // put by, not written over for good
        if uuid.is_none() {
            let _ = std::fs::copy(&path, crate::save_guard::damaged_of(&path));
        }
        if let Err(e) = crate::write_whole(&path, &bytes) {
            log::error!("restoring {} from {}: {e}", path.display(), from.display());
            return Err(NOT_RESTORED);
        }
        self.cache.remove(&path);
        self.leave_select_mode();
        self.opened(id).ok_or(NOT_RESTORED)
    }
}

#[uniffi::export]
impl ProjectLibrary {
    /// The popover of damaged project `id` (a tap on its cell, or Edit with it checked alone).
    pub fn damaged_menu(&self, id: String) -> Option<DamagedMenu> {
        let item = self.inner.lock().damaged(&id)?;
        Some(DamagedMenu {
            title: TITLE.to_owned(),
            description: item.detail,
            rows: [RESTORE, EXPORT, DELETE].map(str::to_owned).to_vec(),
            export_message: EXPORT_MESSAGE.to_owned(),
        })
    }

    /// Restore from Backup on damaged project `id`.
    pub fn restore_damaged(&self, id: String) -> RestoreOutcome {
        let mut st = self.inner.lock();
        if st.damaged(&id).is_none() {
            return RestoreOutcome::Refused { title: NO_BACKUP.to_owned() };
        }
        match st.restore(&id) {
            Ok(path) => RestoreOutcome::Opened { path },
            Err(title) => RestoreOutcome::Refused { title: title.to_owned() },
        }
    }

    /// Export on damaged project `id` (once its alert is answered OK): its file as it is, under its
    /// own name.
    pub fn export_damaged(&self, id: String) -> Option<ExportFile> {
        let mut st = self.inner.lock();
        st.damaged(&id)?;
        let path = st.path_of(&id)?;
        let file_name = path.file_name()?.to_string_lossy().into_owned();
        Some(ExportFile { path: path.to_string_lossy().into_owned(), file_name })
    }

    /// Delete on damaged project `id`: what the alert asks, as the select bar's Delete asks of it.
    pub fn damaged_delete_prompt(&self, id: String) -> Option<DeletePrompt> {
        let item = self.inner.lock().damaged(&id)?;
        Some(DeletePrompt {
            title: format!("Delete \u{201c}{}\u{201d}?", item.detail),
            message: "It will be gone for good. This can't be undone.".to_owned(),
            ids: vec![item.id],
        })
    }
}

#[cfg(test)]
impl ProjectLibrary {
    pub(super) fn set_backups_folder(&self, dir: PathBuf) {
        self.inner.lock().backups = dir;
    }
}

#[cfg(test)]
mod tests {
    use super::super::TapOutcome;
    use super::*;

    /// A library in a folder of its own with its backups beside, a project "Walk" saved there and
    /// backed up twice (the second with another name), then its file damaged past its first entry.
    struct Damaged {
        dir: PathBuf,
        library: std::sync::Arc<ProjectLibrary>,
        file: PathBuf,
        uuid: String,
    }

    impl Damaged {
        fn new(name: &str) -> Damaged {
            let dir = std::env::temp_dir().join(format!("tooncraft-damaged-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let projects = dir.join("projects");
            std::fs::create_dir_all(&projects).unwrap();
            std::fs::write(projects.join(".library"), br#"{"v": 1, "demoHidden": true}"#).unwrap();
            let library = ProjectLibrary::new(projects.to_string_lossy().into_owned());
            library.set_backups_folder(crate::backup::folder_beside(&projects));
            let file = PathBuf::from(
                library
                    .create(super::super::ProjectConfig {
                        name: "Walk".into(),
                        width: 32,
                        height: 16,
                        fps: 12,
                        keyframing: false,
                    })
                    .unwrap(),
            );
            let good = std::fs::read(&file).unwrap();
            let uuid = projfile::peek(&good).unwrap().id;
            Damaged { dir, library, file, uuid }
        }

        fn backups(&self) -> PathBuf {
            self.dir.join("Backup").join(format!("Walk ({})", self.uuid))
        }

        /// The project's file as it is now, cut short (its list of entries gone).
        fn damage(&self) {
            let bytes = std::fs::read(&self.file).unwrap();
            std::fs::write(&self.file, &bytes[..300]).unwrap();
        }
    }

    impl Drop for Damaged {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn renamed(bytes: &[u8], name: &str) -> Vec<u8> {
        let mut opened = projfile::read(bytes).unwrap();
        opened.project.name = name.to_owned();
        projfile::write(&opened.project, &opened.state, 1_800_000_000).unwrap()
    }

    /// The project in `bytes` named `name`, as a save at `seconds` wrote it.
    fn saved_at(bytes: &[u8], name: &str, seconds: i64) -> Vec<u8> {
        let mut opened = projfile::read(bytes).unwrap();
        opened.project.name = name.to_owned();
        projfile::write(&opened.project, &opened.state, seconds).unwrap()
    }

    #[test]
    fn restore_puts_back_the_copy_kept_at_the_save_before_unless_a_backup_was_saved_later() {
        let d = Damaged::new("kept");
        let good = std::fs::read(&d.file).unwrap();
        let id = "Walk.tsproj".to_owned();
        let name = |d: &Damaged| projfile::peek(&std::fs::read(&d.file).unwrap()).unwrap().name;
        // the save before left its copy beside the file; no backup was ever made
        let previous = crate::save_guard::previous_of(&d.file);
        std::fs::write(&previous, saved_at(&good, "Kept", 1_800_000_100)).unwrap();
        d.damage();
        assert_eq!(d.library.view().items[0].kind, ItemKind::Damaged);
        // must-fail: without the copy counted, "No Backup Found" and the work stays out of reach
        let RestoreOutcome::Opened { path } = d.library.restore_damaged(id.clone()) else { panic!("restored") };
        assert_eq!(PathBuf::from(&path), d.file);
        assert_eq!(name(&d), "Kept");
        // a backup saved before that copy doesn't take its place
        std::fs::create_dir_all(d.backups()).unwrap();
        std::fs::write(d.backups().join("Backup 1.tsproj"), saved_at(&good, "Older", 1_800_000_000)).unwrap();
        d.damage();
        assert!(matches!(d.library.restore_damaged(id.clone()), RestoreOutcome::Opened { .. }));
        assert_eq!(name(&d), "Kept");
        // one saved after it does
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(d.backups().join("Backup 2.tsproj"), saved_at(&good, "Newer", 1_800_000_200)).unwrap();
        d.damage();
        assert!(matches!(d.library.restore_damaged(id.clone()), RestoreOutcome::Opened { .. }));
        assert_eq!(name(&d), "Newer");
        // another project's copy left under this file's name isn't taken for it
        let mut other = projfile::read(&good).unwrap();
        other.project.file.project = projfile::random_uuid();
        std::fs::write(&previous, projfile::write(&other.project, &other.state, 1_800_000_300).unwrap()).unwrap();
        d.damage();
        assert!(matches!(d.library.restore_damaged(id.clone()), RestoreOutcome::Opened { .. }));
        assert_eq!(name(&d), "Newer");
        // a file that no longer names its project: the copy beside it is put back, and the file
        // put by rather than gone, should it have been another project's
        std::fs::write(&d.file, b"no project at all").unwrap();
        assert!(matches!(d.library.restore_damaged(id), RestoreOutcome::Opened { .. }));
        assert_eq!(projfile::peek(&std::fs::read(&d.file).unwrap()).unwrap().id, other.project.file.project);
        assert_eq!(std::fs::read(crate::save_guard::damaged_of(&d.file)).unwrap(), b"no project at all");
    }

    #[test]
    fn restore_takes_the_newest_backup_of_a_project_renamed_between_backups() {
        let d = Damaged::new("names");
        let good = std::fs::read(&d.file).unwrap();
        let id = "Walk.tsproj".to_owned();
        let name = |d: &Damaged| projfile::peek(&std::fs::read(&d.file).unwrap()).unwrap().name;
        // backed up under one name, renamed, backed up again: a folder of backups under each name
        let under = |n: &str| d.dir.join("Backup").join(format!("{n} ({})", d.uuid));
        let (first, second) = (under("Azure"), under("Zebra"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(first.join("Backup 1.tsproj"), renamed(&good, "Old")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(second.join("Backup 1.tsproj"), renamed(&good, "New")).unwrap();
        d.damage();
        assert!(matches!(d.library.restore_damaged(id.clone()), RestoreOutcome::Opened { .. }));
        assert_eq!(name(&d), "New");
        // must-fail either here or above, whichever folder the system lists first: the newest
        // backup now lies in the other one
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(first.join("Backup 2.tsproj"), renamed(&good, "Newest")).unwrap();
        d.damage();
        assert!(matches!(d.library.restore_damaged(id), RestoreOutcome::Opened { .. }));
        assert_eq!(name(&d), "Newest");
    }

    #[test]
    fn a_damaged_cell_opens_its_popover_and_restore_puts_its_newest_backup_back() {
        let d = Damaged::new("restore");
        let good = std::fs::read(&d.file).unwrap();
        std::fs::create_dir_all(d.backups()).unwrap();
        std::fs::write(d.backups().join("Backup 1.tsproj"), renamed(&good, "Older")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(d.backups().join("Backup 2.tsproj"), renamed(&good, "Newer")).unwrap();
        std::fs::write(d.backups().join("notes.txt"), b"not a backup").unwrap();
        d.damage();
        let id = "Walk.tsproj".to_owned();
        assert_eq!(d.library.view().items[0].kind, ItemKind::Damaged);
        assert_eq!(d.library.tap(id.clone()), TapOutcome::DamagedMenu);
        let menu = d.library.damaged_menu(id.clone()).unwrap();
        assert_eq!((menu.title.as_str(), menu.description.as_str()), ("Corrupted Project", "Walk"));
        assert_eq!(menu.rows, ["Restore from Backup", "Export", "Delete"]);
        assert!(d.library.damaged_menu("Nothing.tsproj".into()).is_none());
        // Edit with it checked alone opens the popover too
        d.library.long_press(id.clone());
        assert_eq!(d.library.edit_selected(), TapOutcome::DamagedMenu);
        assert!(d.library.view().selecting);
        // the newest backup put back, to open; the cell a project again
        let RestoreOutcome::Opened { path } = d.library.restore_damaged(id.clone()) else { panic!("restored") };
        assert_eq!(PathBuf::from(&path), d.file);
        assert_eq!(projfile::peek(&std::fs::read(&d.file).unwrap()).unwrap().name, "Newer");
        let item = d.library.view().items[0].clone();
        assert_eq!((item.kind, item.name.as_str(), d.library.view().selecting), (ItemKind::Project, "Newer", false));
        d.library.settled();
        assert_eq!(d.library.reopen(), Some(path));
        assert!(d.library.damaged_menu(id).is_none(), "no longer damaged");
    }

    #[test]
    fn without_a_backup_or_with_a_broken_one_the_file_stays_as_it_was() {
        let d = Damaged::new("none");
        d.damage();
        let id = "Walk.tsproj".to_owned();
        let damaged = std::fs::read(&d.file).unwrap();
        let refused = |t: &str| RestoreOutcome::Refused { title: t.to_owned() };
        assert_eq!(d.library.restore_damaged(id.clone()), refused("No Backup Found"));
        // another project's backups don't count
        let other = d.dir.join("Backup").join("Walk (00000000-0000-4000-8000-000000000000)");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("Backup 1.tsproj"), b"x").unwrap();
        assert_eq!(d.library.restore_damaged(id.clone()), refused("No Backup Found"));
        // its own folder, empty, then holding a backup that isn't a project
        std::fs::create_dir_all(d.backups()).unwrap();
        assert_eq!(d.library.restore_damaged(id.clone()), refused("No Backup Found"));
        std::fs::write(d.backups().join("Backup 1.tsproj"), b"broken too").unwrap();
        assert_eq!(d.library.restore_damaged(id.clone()), refused("The Backup Couldn't Be Restored"));
        assert_eq!(std::fs::read(&d.file).unwrap(), damaged);
        // a file damaged at its very start names no project
        std::fs::write(&d.file, b"nothing").unwrap();
        assert_eq!(d.library.restore_damaged(id), refused("No Backup Found"));
        assert_eq!(damaged_notice_seconds(), 2.0);
    }

    #[test]
    fn export_hands_the_damaged_file_out_and_delete_asks_first() {
        let d = Damaged::new("export");
        d.damage();
        let id = "Walk.tsproj".to_owned();
        let file = d.library.export_damaged(id.clone()).unwrap();
        assert_eq!((PathBuf::from(&file.path), file.file_name.as_str()), (d.file.clone(), "Walk.tsproj"));
        let ask = d.library.damaged_delete_prompt(id.clone()).unwrap();
        assert_eq!(ask.title, "Delete \u{201c}Walk\u{201d}?");
        assert_eq!(ask.ids, std::slice::from_ref(&id));
        d.library.delete_items(ask.ids).unwrap();
        assert!(!d.file.exists());
        assert!(d.library.export_damaged(id).is_none());
    }

    #[test]
    fn the_popover_is_the_help_cards_size_in_the_screens_middle() {
        let h = card_height();
        assert_eq!(h, 75.0 + 1.0 + 174.0 + 2.0 + 4.0);
        // as measured on a portrait screen: x 172-572, y 438.5-694.5
        let p = damaged_popover_place(744.0, 1133.0);
        assert_eq!((p.card.x, p.card.y, p.card.width, p.card.height), (172.0, 438.5, 400.0, 256.0));
    }
}
