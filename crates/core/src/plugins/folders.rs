//! Folders outside the app granted to plugins (`docs/plugins.md`, Folders): a plugin's card shows
//! each folder control its manifest lists; the folder someone picks there is kept for that plugin
//! alone (`<plugins>/<id>/folders.json`, the shared host's [`Grants`], under the control's key) and
//! reached through `files.list/read/write/rename { folder }` and nothing else. The app's way into a
//! folder is the platform's: Android's document trees (the interface's [`FolderAccess`]), plain
//! paths on the desktop.

use std::path::Path;
use std::sync::Arc;

use craft_plugin_host::folders::{self as shared, Grant, Grants};

/// A file in a folder: its name, size in bytes, and when it was last changed (milliseconds since
/// 1970).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FolderEntry {
    pub name: String,
    pub size: u64,
    pub modified_ms: i64,
}

/// Why the app's way into a folder couldn't do something.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Error)]
pub enum FolderError {
    /// The folder can't be reached: it is gone, or the app's permission to it was lost.
    Unreachable { reason: String },
    /// Something else went wrong (a write cut short, no room): the folder is as it was.
    Failed { reason: String },
}

impl std::fmt::Display for FolderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FolderError::Unreachable { reason } => write!(f, "the folder can't be reached: {reason}"),
            FolderError::Failed { reason } => write!(f, "{reason}"),
        }
    }
}

impl From<uniffi::UnexpectedUniFFICallbackError> for FolderError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> FolderError {
        FolderError::Failed { reason: e.reason }
    }
}

/// The platform's way into the folders picked for plugins, each at a `location` its folder picker
/// gave (a document tree's address on Android): only what the folders need, and nothing that takes
/// a file away.
#[uniffi::export(with_foreign)]
pub trait FolderAccess: Send + Sync {
    /// The files directly in the folder, its folders and hidden files left out.
    fn list(&self, location: String) -> Result<Vec<FolderEntry>, FolderError>;
    /// The local file `from` written into the folder as `name`, whole: beside it first and put in
    /// its place only once all of it is there. The file as it is now.
    fn write_whole(&self, location: String, name: String, from: String) -> Result<FolderEntry, FolderError>;
    /// The folder's file `name` copied whole to the local file `to`.
    fn read_whole(&self, location: String, name: String, to: String) -> Result<(), FolderError>;
    /// The folder's file `from` named `to`, never over a file there: the file as it is now.
    fn rename(&self, location: String, from: String, to: String) -> Result<FolderEntry, FolderError>;
}

/// The platform's access as the shared host reaches folders.
pub(crate) struct Platform(pub Arc<dyn FolderAccess>);

fn entry(e: FolderEntry) -> shared::FolderEntry {
    shared::FolderEntry { name: e.name, size: e.size, modified_ms: e.modified_ms }
}

fn error(e: FolderError) -> shared::FolderError {
    match e {
        FolderError::Unreachable { reason } => shared::FolderError::Unreachable(reason),
        FolderError::Failed { reason } => shared::FolderError::Failed(reason),
    }
}

fn path_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

impl shared::FolderAccess for Platform {
    fn list(&self, location: &str) -> Result<Vec<shared::FolderEntry>, shared::FolderError> {
        self.0.list(location.to_owned()).map(|l| l.into_iter().map(entry).collect()).map_err(error)
    }

    fn write_whole(&self, location: &str, name: &str, from: &Path) -> Result<shared::FolderEntry, shared::FolderError> {
        self.0.write_whole(location.to_owned(), name.to_owned(), path_text(from)).map(entry).map_err(error)
    }

    fn read_whole(&self, location: &str, name: &str, to: &Path) -> Result<(), shared::FolderError> {
        self.0.read_whole(location.to_owned(), name.to_owned(), path_text(to)).map_err(error)
    }

    fn rename(&self, location: &str, from: &str, to: &str) -> Result<shared::FolderEntry, shared::FolderError> {
        self.0.rename(location.to_owned(), from.to_owned(), to.to_owned()).map(entry).map_err(error)
    }
}

/// Plugin `id`'s folders as kept in `store`.
pub(crate) fn grants(store: &Path, id: &str) -> Grants {
    Grants::read(store, id)
}

/// Folder control `key` of plugin `id` (kept in `store`) given the folder at `location`, called
/// `label` (none: taken back); whether it was kept. What the plugin noted of the folder before
/// (`files.note`) goes either way: it was of another folder. While the folders kept can't be read,
/// nothing changes (they would be written over with this one alone).
pub(crate) fn choose(store: &Path, id: &str, key: &str, chosen: Option<(String, String)>) -> bool {
    let mut grants = match Grants::to_change(store, id) {
        Ok(grants) => grants,
        Err(e) => {
            log::warn!("a plugin's folders can't be read just now: {id}: {e}");
            return false;
        }
    };
    let notes = store.join(id).join(shared::NOTES_FOLDER).join(format!("{key}.json"));
    if let Err(e) = std::fs::remove_file(&notes)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("a plugin's notes of its folder couldn't be let go of: {id}: {e}");
    }
    match chosen {
        Some((location, label)) => grants.insert(key, Grant { location, label }),
        None => {
            grants.revoke(key);
        }
    }
    grants
        .write(&super::package::ToonStorage, store, id)
        .map_err(|e| log::warn!("a plugin's folder couldn't be kept: {id}: {e}"))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_picked_on_a_card_arent_written_over_while_they_cant_be_read() {
        let store = crate::plugins::tests::store("unread-folders");
        let id = "jane.sync";
        std::fs::create_dir_all(store.join(id).join(shared::NOTES_FOLDER)).unwrap();
        let pick = |key, at: &str| choose(&store, id, key, Some((at.to_owned(), at.to_owned())));
        assert!(pick("a", "/a"));
        let notes = store.join(id).join(shared::NOTES_FOLDER).join("a.json");
        std::fs::write(&notes, b"{}").unwrap();
        let before = grants(&store, id);
        let Some(shut) = crate::unreadable_tests::Shut::at(&store.join(id).join(shared::GRANTS_FILE)) else { return };
        assert!(!pick("b", "/b"), "not kept, rather than alone");
        assert!(!choose(&store, id, "a", None) && !pick("a", "/c"));
        drop(shut);
        assert_eq!(grants(&store, id), before);
        assert!(notes.exists(), "its notes of the folder it still has");
        assert!(pick("b", "/b"));
        assert_eq!(grants(&store, id).all().count(), 2);
        let _ = std::fs::remove_dir_all(store);
    }
}
