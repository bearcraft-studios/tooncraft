//! Backups of the open project and the reminder to make one.
//!
//! The project counts the whole minutes it has been open in the editor since it was last backed
//! up (kept in its file). Each clip opened in the editor starts a clock that adds a minute every
//! 60 seconds; after each minute, and when a clip opens, the reminder looks whether the count has
//! reached Settings' interval and, if so, shows its card: not while reminders are off, an alert is
//! up or a card already shows, and while a pointer is down or the animation plays it looks again
//! every 2 seconds. Later and Backup now put the count back to 0, as does the end of every backup.
//!
//! A backup is the project's file copied into its own folder of backups as "Backup N" (N one more
//! than the highest there), the lowest numbers taken away once a backup has been made so that as
//! many as Settings keeps remain; and once a day the newest is also kept as "Backup LT", which
//! isn't counted.

use std::path::{Path, PathBuf};

use crate::alert::Bounds;
use crate::chrome::{self, Theme};

/// The clock's step, and how soon the reminder looks again while the screen is busy.
pub const TICK_SECONDS: f64 = 60.0;
pub const RETRY_SECONDS: f64 = 2.0;
/// How long the title-only alert after a backup stays.
pub const NOTICE_SECONDS: f32 = 1.0;
/// Minutes between the long-term copies.
pub const LONG_INTERVAL_MINUTES: i64 = 1440;

/// The card: its left (beside the tool bar), its gap under the top bar or the breadcrumb, its
/// size and corners; the title's and message's boxes (from the card's top, as wide as the card
/// less twice their inset); the buttons' row (from the card's bottom), the side margins, the
/// share the first takes, and the second's corners; the type sizes (the interface font sized to the
/// measured capitals of bold 18 and 12, regular 18 and bold 17).
pub const CARD_X: f32 = 60.0;
pub const CARD_GAP: f32 = 10.0;
pub const CARD_WIDTH: f32 = 260.0;
pub const CARD_HEIGHT: f32 = 160.0;
pub const CARD_RADIUS: f32 = 14.0;
pub const TEXT_INSET: f32 = 20.0;
pub const TITLE_TOP: f32 = 14.0;
pub const TITLE_HEIGHT: f32 = 25.0;
pub const MESSAGE_GAP: f32 = 4.0;
pub const MESSAGE_HEIGHT: f32 = 60.0;
pub const BUTTON_HEIGHT: f32 = 40.0;
pub const BUTTON_MARGIN: f32 = 10.0;
pub const LATER_SHARE: f32 = 0.34;
pub const BUTTON_RADIUS: f32 = 8.0;
pub const TITLE_SIZE: f32 = 17.5;
pub const MESSAGE_SIZE: f32 = 11.75;
pub const LATER_SIZE: f32 = 17.5;
pub const BACKUP_SIZE: f32 = 16.5;

/// The card's words.
pub const TITLE: &str = "Backup Time";
pub const MESSAGE: &str = "This project hasn't been backed up for a while. Put a copy of it aside now?";
pub const LATER: &str = "Later";
pub const BACKUP_NOW: &str = "Backup now";
/// The titles of the alert after a backup.
pub const BACKED_UP: &str = "Project Backed Up";
pub const NOT_BACKED_UP: &str = "Backup Failed";
/// The sheet over Settings while Backup Now saves and copies the project (off the interface's thread).
pub const BACKING_UP: &str = "Backing Up";

/// What the reminder looks at besides its count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gate {
    /// Settings' Backup Reminders Enabled and Reminder Interval in Minutes.
    pub enabled: bool,
    pub interval: u32,
    /// An alert is up in the editor.
    pub alert_up: bool,
    /// A pointer is down, or the animation plays.
    pub busy: bool,
}

/// The reminder of the project open in the editor.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Reminder {
    /// Whole minutes open since the last backup.
    pub minutes: u32,
    /// The card shows.
    pub card: bool,
    /// When the next minute is counted (the session's clock); none while no clip is open.
    next: Option<f64>,
    /// When to look again after a busy screen put it off.
    retry: Option<f64>,
    /// The clip whose editing the clock counts.
    clip: Option<u64>,
}

impl Reminder {
    /// A project opened with `minutes` counted: a clock for its clip starts and the reminder looks
    /// at once.
    pub fn open(&mut self, minutes: u32, now: f64, clip: Option<u64>, gate: Gate) -> bool {
        *self = Reminder { minutes, ..Reminder::default() };
        self.start(now, clip);
        self.check(now, gate)
    }

    fn start(&mut self, now: f64, clip: Option<u64>) {
        self.card = false;
        self.next = Some(now + TICK_SECONDS);
        self.retry = None;
        self.clip = clip;
    }

    /// The editor let go of its project: no clock, no card.
    pub fn close(&mut self) {
        self.card = false;
        self.next = None;
        self.retry = None;
        self.clip = None;
    }

    /// Seconds until the reminder wants [`Reminder::tick`]: 0 when another clip opened.
    pub fn due(&self, now: f64, clip: Option<u64>) -> Option<f64> {
        let next = self.next?;
        if clip != self.clip {
            return Some(0.0);
        }
        let at = self.retry.map_or(next, |r| r.min(next));
        Some((at - now).max(0.0))
    }

    /// The clock moves on to `now`: another clip opened starts a new clock (the card goes, and
    /// shows again if still due); a minute past adds one (one only, however late: time away from
    /// the app isn't counted) and looks; a put-off look happens. True when the card came up or
    /// went.
    pub fn tick(&mut self, now: f64, clip: Option<u64>, gate: Gate) -> bool {
        let Some(next) = self.next else { return false };
        let had = self.card;
        let look = if clip != self.clip {
            self.start(now, clip);
            true
        } else if now >= next {
            self.minutes = self.minutes.saturating_add(1);
            self.next = Some(now + TICK_SECONDS);
            true
        } else if self.retry.is_some_and(|r| now >= r) {
            self.retry = None;
            true
        } else {
            false
        };
        if look {
            self.check(now, gate);
        }
        self.card != had
    }

    /// Shows the card if it is due now; true when it came up.
    fn check(&mut self, now: f64, gate: Gate) -> bool {
        if !gate.enabled || gate.alert_up || self.card || self.minutes < gate.interval.max(1) {
            return false;
        }
        if gate.busy {
            self.retry = Some(now + RETRY_SECONDS);
            return false;
        }
        self.retry = None;
        self.card = true;
        true
    }

    /// Later, or Backup now (before its backup), or the end of any backup: the card goes and the
    /// count starts again.
    pub fn reset(&mut self) {
        self.card = false;
        self.minutes = 0;
        self.retry = None;
    }
}

/// The card as both interfaces draw it, in the editor's units from its top left.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BackupCard {
    pub card: Bounds,
    pub radius: f32,
    /// The title on one line, centred in its box; the message wrapped to its box's width and
    /// centred in it both ways.
    pub title: Bounds,
    pub message: Bounds,
    /// Later: its label centred, no ground. Backup now: a filled box with corners.
    pub later: Bounds,
    pub backup: Bounds,
    pub button_radius: f32,
    pub title_size: f32,
    pub message_size: f32,
    pub later_size: f32,
    pub backup_size: f32,
    pub fill: u32,
    /// The card's ground lets a little of what is under it through.
    pub fill_alpha: f32,
    pub title_colour: u32,
    pub message_colour: u32,
    pub later_colour: u32,
    pub backup_fill: u32,
    pub backup_text: u32,
    pub title_text: String,
    pub message_text: String,
    pub later_text: String,
    pub backup_label: String,
}

/// The card under the top bar of an editor whose top (the screen's safe inset) is `top`, or under
/// the breadcrumb while a symbol is open (`crumb`), in the theme `light` picks.
#[uniffi::export]
pub fn backup_card_layout(top: f32, crumb: bool, light: bool) -> BackupCard {
    let top = if top.is_finite() { top.max(0.0) } else { 0.0 };
    let under = if crumb { top + chrome::CRUMB_Y + chrome::CRUMB_HEIGHT } else { top + chrome::TOP_BAR };
    let card = Bounds { x: CARD_X, y: under + CARD_GAP, width: CARD_WIDTH, height: CARD_HEIGHT };
    let text_width = CARD_WIDTH - 2.0 * TEXT_INSET;
    let title = Bounds { x: card.x + TEXT_INSET, y: card.y + TITLE_TOP, width: text_width, height: TITLE_HEIGHT };
    let message = Bounds { x: title.x, y: title.bottom() + MESSAGE_GAP, width: text_width, height: MESSAGE_HEIGHT };
    let row = card.bottom() - BUTTON_MARGIN - BUTTON_HEIGHT;
    let span = CARD_WIDTH - 2.0 * BUTTON_MARGIN;
    let later = Bounds { x: card.x + BUTTON_MARGIN, y: row, width: span * LATER_SHARE, height: BUTTON_HEIGHT };
    let backup = Bounds { x: later.right(), y: row, width: span - later.width, height: BUTTON_HEIGHT };
    let t: &Theme = chrome::theme_of(light);
    let fill = t.background4;
    BackupCard {
        card,
        radius: CARD_RADIUS,
        title,
        message,
        later,
        backup,
        button_radius: BUTTON_RADIUS,
        title_size: TITLE_SIZE,
        message_size: MESSAGE_SIZE,
        later_size: LATER_SIZE,
        backup_size: BACKUP_SIZE,
        fill,
        fill_alpha: 0.96,
        title_colour: chrome::over(t.foreground, 0.9, fill),
        message_colour: chrome::over(t.foreground, 0.5, fill),
        later_colour: chrome::over(t.foreground, 0.8, fill),
        backup_fill: chrome::over(t.accent1, if light { 0.7 } else { 0.3 }, fill),
        backup_text: 0xFFFFFF,
        title_text: TITLE.to_owned(),
        message_text: MESSAGE.to_owned(),
        later_text: LATER.to_owned(),
        backup_label: BACKUP_NOW.to_owned(),
    }
}

/// The folder the backups go in: beside the app's folder `dir` (its settings' or its projects').
pub(crate) fn folder_beside(dir: &Path) -> PathBuf {
    dir.with_file_name("Backup")
}

/// The folder of backups of the project named `name` with UUID `id`, in `backups`.
pub(crate) fn folder_for(backups: &Path, name: &str, id: &str) -> PathBuf {
    let stem = crate::library::safe_stem(&format!("{name} ({id})"));
    backups.join(stem)
}

/// The number of a numbered backup's file name ("Backup 7.ext" → 7).
fn number_of(file: &str, ext: &str) -> Option<u64> {
    file.strip_prefix("Backup ")?.strip_suffix(&format!(".{ext}"))?.parse().ok()
}

/// Copies the project file `file` into `folder` as the next numbered backup; once it is there, the
/// lowest numbers go until `keep` remain, and if the long-term copy was last written a day or more
/// before `now` (or there is none and the project was made, at `created`, a day or more before)
/// the new one is copied over it too. Times in seconds since 1970. Returns the new backup's path.
pub(crate) fn write(
    file: &Path,
    folder: &Path,
    keep: usize,
    now: i64,
    created: Option<i64>,
) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let ext = file.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let mut numbers: Vec<u64> = std::fs::read_dir(folder)?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|n| number_of(&n, &ext))
        .collect();
    numbers.sort_unstable();
    let next = numbers.last().map_or(1, |n| n.saturating_add(1));
    let to = folder.join(format!("Backup {next}.{ext}"));
    // (copied a piece at a time, the changes kept beside it put in: a big project's file is never
    // held whole)
    crate::copy_project_while(file, &to, |_| true)?;
    // the newest `keep` stay (the new one among them)
    numbers.push(next);
    let extra = numbers.len().saturating_sub(keep.max(1));
    for n in numbers.iter().take(extra) {
        let old = folder.join(format!("Backup {n}.{ext}"));
        if let Err(e) = std::fs::remove_file(&old) {
            log::warn!("an old backup stays: {}: {e}", old.display());
        }
    }
    // the long-term copy, once a day
    let long = folder.join(format!("Backup LT.{ext}"));
    let written = std::fs::metadata(&long)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let from = written.or(created).unwrap_or(now);
    let stale = now.saturating_sub(from) / 60 >= LONG_INTERVAL_MINUTES;
    if stale && let Err(e) = copy_whole(&to, &long) {
        log::warn!("the long-term backup wasn't kept: {}: {e}", long.display());
    }
    Ok(to)
}

/// Copies `from` to `to` through a file beside it, a piece at a time, and moves it over `to` once
/// the disk holds it all: a copy cut short leaves `to` as it was and nothing beside it.
fn copy_whole(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut beside = to.as_os_str().to_owned();
    beside.push(".saving");
    let beside = PathBuf::from(beside);
    let copied = (|| {
        std::fs::copy(from, &beside)?;
        // (opened to write: Windows flushes a file to the disk only through a handle that may)
        std::fs::OpenOptions::new().write(true).open(&beside)?.sync_all()?;
        std::fs::rename(&beside, to)
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    copied
}

#[cfg(test)]
mod tests;
