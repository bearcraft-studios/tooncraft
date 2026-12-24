//! The projects as plugins reach them (`gallery.list`, `document.export`, `gallery.import`; the
//! shared host's `documents`): the projects screen's library, each project known by its own id
//! (its file keeps it through renames and moves), written out as Share hands it (the project file
//! itself), and project files brought in new, beside another or in another's place.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use craft_plugin_host::documents::{DocumentAccess, DocumentEntry, DocumentError, Exported, Naming, Placing};
use tooncraft_engine::projfile;

use crate::library::{DocumentFile, ProjectLibrary};

#[cfg(test)]
mod tests;

/// The extensions of the files the app brings in as projects.
pub(crate) fn extensions() -> Vec<String> {
    vec![projfile::EXTENSION.to_owned()]
}

/// The library and the session (whose open project is `open`), as plugins reach them.
pub(crate) struct Projects {
    pub library: Arc<ProjectLibrary>,
    pub session: Option<Weak<crate::Shared>>,
}

impl Projects {
    /// The file of the project open in the editor, if one is.
    fn open_file(&self) -> Option<PathBuf> {
        let shared = self.session.as_ref()?.upgrade()?;
        shared.state.lock().file.clone()
    }

    fn entry(&self, d: &DocumentFile, open: Option<&Path>) -> DocumentEntry {
        DocumentEntry {
            document: d.document.clone(),
            name: d.name.clone(),
            file_name: crate::library::safe_stem(&d.name),
            extension: projfile::EXTENSION.to_owned(),
            revision: d.revision.clone(),
            open: open.is_some_and(|o| same(o, &d.path)),
            stack: d.stack.clone(),
            modified_ms: d.modified_ms,
        }
    }
}

/// Whether two paths are one file.
fn same(a: &Path, b: &Path) -> bool {
    a == b || std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(a, b)| a == b)
}

impl DocumentAccess for Projects {
    fn list(&self) -> Result<Vec<DocumentEntry>, DocumentError> {
        let open = self.open_file();
        Ok(self.library.documents().iter().map(|d| self.entry(d, open.as_deref())).collect())
    }

    fn export(&self, document: Option<&str>, format: &str, to: &Path) -> Result<Exported, DocumentError> {
        if format != "document" {
            return Err(DocumentError::Unsupported(format!("ToonCraft doesn't write `{format}`")));
        }
        let documents = self.library.documents();
        let open = self.open_file();
        let found = match document {
            Some(id) => documents.iter().find(|d| d.document == id),
            None => documents.iter().find(|d| open.as_deref().is_some_and(|o| same(o, &d.path))),
        };
        let d = found.ok_or_else(|| DocumentError::NotFound("no such project".to_owned()))?;
        // what Share hands out: the project file as last saved (written whole, never half), called off
        // when it is saved again meanwhile (the next time)
        let as_listed = |_: f32| {
            std::fs::metadata(&d.path).is_ok_and(|now| crate::library::revision_of(&d.path, &now) == d.revision)
        };
        match crate::copy_project_while(&d.path, to, as_listed) {
            Ok(true) => {}
            Ok(false) => return Err(DocumentError::Busy("it was being saved".to_owned())),
            Err(e) => return Err(DocumentError::Failed(e.to_string())),
        }
        Ok(Exported { revision: d.revision.clone(), extension: projfile::EXTENSION.to_owned() })
    }

    fn import(
        &self,
        from: &Path,
        file: &str,
        placing: Placing<'_>,
        naming: Naming<'_>,
    ) -> Result<DocumentEntry, DocumentError> {
        let ends = Path::new(file).extension().is_some_and(|e| e.eq_ignore_ascii_case(projfile::EXTENSION));
        if !ends {
            return Err(DocumentError::Unsupported(format!("{file} isn't a ToonCraft project")));
        }
        let open = self.open_file();
        let placing = match placing {
            Placing::New => crate::library::Placing::New,
            Placing::Beside(id) => crate::library::Placing::Beside(id.to_owned()),
            Placing::Replace(id) => {
                let documents = self.library.documents();
                let d = documents
                    .iter()
                    .find(|d| d.document == id)
                    .ok_or_else(|| DocumentError::NotFound("no such project".to_owned()))?;
                if open.as_deref().is_some_and(|o| same(o, &d.path)) {
                    return Err(DocumentError::Busy("that project is open".to_owned()));
                }
                crate::library::Placing::Replace(id.to_owned())
            }
        };
        let bytes = std::fs::read(from).map_err(|e| DocumentError::Failed(e.to_string()))?;
        let summary = projfile::peek(&bytes)
            .map_err(|_| DocumentError::Unsupported(format!("{file} isn't a ToonCraft project")))?;
        let name = match naming {
            Naming::AsItCame => None,
            Naming::Named(name) => Some(name.trim().to_owned()).filter(|n| !n.is_empty()),
            Naming::Suffixed(suffix) => Some(format!("{} ({suffix})", summary.name)),
        };
        let path =
            self.library.bring_in(&bytes, &placing, name).map_err(|e| DocumentError::Failed(format!("{e:?}")))?;
        let documents = self.library.documents();
        let d = documents
            .iter()
            .find(|d| same(&d.path, &path))
            .ok_or_else(|| DocumentError::Failed("the project brought in isn't listed".to_owned()))?;
        Ok(self.entry(d, open.as_deref()))
    }
}
