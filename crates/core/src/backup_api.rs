//! The backup reminder and Backup Now, for the interfaces.

use std::path::PathBuf;

use crate::backup::{self, BackupCard, Gate};
use crate::settings::Pref;
use crate::{Session, State};

/// What a backup ended in: the title of the alert that says so (no message, no buttons), shown for
/// `seconds` and gone by itself.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BackupNotice {
    pub title: String,
    pub done: bool,
    pub seconds: f32,
}

impl State {
    /// What the reminder looks at besides its count; `alert_up` as the interface says.
    pub(crate) fn backup_gate(&self, alert_up: bool) -> Gate {
        Gate {
            enabled: self.prefs.on(Pref::BackupReminders),
            interval: self.prefs.number(Pref::BackupInterval).round().max(1.0) as u32,
            alert_up,
            busy: self.touches.any_down() || self.editor.playing(),
        }
    }

    /// The folder backups go in: beside the settings' folder.
    fn backups_dir(&self) -> Option<PathBuf> {
        Some(backup::folder_beside(self.settings_dir.as_ref()?))
    }
}

/// The reminder's card goes and its count starts again, and the next save writes the project's
/// file whatever else changed: a count kept alone saves nothing, so its 0 would wait for another
/// change, and the project opened again before one (Projects and back, the app started again)
/// read the old count and showed the card straight away.
fn counted_again(st: &mut State) {
    st.backup.reset();
    st.saved = None;
}

#[uniffi::export]
impl Session {
    /// Seconds until the backup reminder wants [`Session::backup_tick`] (none while no project is
    /// open in the editor).
    pub fn backup_due(&self) -> Option<f64> {
        let now = self.shared.now();
        self.with(|st| {
            let clip = st.editor.clip().map(|c| c.id);
            st.backup.due(now, clip)
        })
    }

    /// The reminder's clock moves on (call when [`Session::backup_due`] says); `alert_up` while the
    /// interface shows an alert over the editor. True when its card came up or went.
    pub fn backup_tick(&self, alert_up: bool) -> bool {
        let now = self.shared.now();
        self.with(|st| {
            let clip = st.editor.clip().map(|c| c.id);
            let gate = st.backup_gate(alert_up);
            st.backup.tick(now, clip, gate)
        })
    }

    /// The reminder's card while it shows, laid out under an editor whose top inset is `top`.
    pub fn backup_card(&self, top: f32) -> Option<BackupCard> {
        self.with(|st| {
            if !st.backup.card {
                return None;
            }
            let light = st.prefs.index(Pref::Theme) == 1;
            Some(backup::backup_card_layout(top, st.editor.symbol_path().is_some(), light))
        })
    }

    /// The card's Later: it goes, and the count starts again (in the project's file too, at the
    /// next save).
    pub fn backup_later(&self) {
        self.with(counted_again);
    }

    /// The card's Backup now, and Settings' Backup Now: the project is saved and a copy put with
    /// its backups; the count starts again (before and after).
    pub fn backup_project(&self) -> BackupNotice {
        self.with(counted_again);
        let result = self.write_backup();
        self.with(|st| st.backup.reset());
        match result {
            Ok(_) => BackupNotice { title: backup::BACKED_UP.into(), done: true, seconds: backup::NOTICE_SECONDS },
            Err(e) => {
                log::warn!("the backup failed: {e}");
                BackupNotice { title: backup::NOT_BACKED_UP.into(), done: false, seconds: backup::NOTICE_SECONDS }
            }
        }
    }

    /// The minutes the open project has been open since its last backup.
    pub fn minutes_since_backup(&self) -> u32 {
        self.with(|st| st.backup.minutes)
    }
}

impl Session {
    /// Saves the project and copies its file into its folder of backups; the new backup's path.
    pub(crate) fn write_backup(&self) -> Result<PathBuf, String> {
        self.save().map_err(|e| e.to_string())?;
        let (file, dir, keep, name, id, created) = self.with(|st| {
            let p = &st.editor.project;
            let created = p.file.created.as_deref().and_then(tooncraft_engine::projfile::parse_date);
            (
                st.file.clone(),
                st.backups_dir(),
                st.prefs.number(Pref::BackupsKept).round().max(1.0) as usize,
                p.name.clone(),
                p.file.project.clone(),
                created,
            )
        });
        let file = file.ok_or("The project isn't kept in a file yet.")?;
        let dir = dir.ok_or("There's no folder to keep backups in.")?;
        let folder = backup::folder_for(&dir, &name, &id);
        backup::write(&file, &folder, keep, crate::unix_now(), created).map_err(|e| e.to_string())
    }
}
