//! The plugin store: an app's list of plugins, kept in a GitHub repository of the app's own
//! (`plugins.json`, with `stats.json` beside it: [`Sources::github`]), each plugin's newest release in
//! its author's own repository or, for a plugin in a folder of the list's repository ([`Home`]), in
//! that one, and what an app keeps of them, the same in every app (each app's
//! `docs/plugin-store.md`).
//!
//! - [`read_list`] and [`read_stats`]: the list and its downloads, an entry that breaks a rule
//!   skipped ([`Skipped`]) and the rest kept.
//! - [`listings`]: what Browse shows: the plugins that run in this app and its version, searched and
//!   sorted, each with whether it is installed and whether a newer release is known.
//! - [`read_release`]: a release as GitHub answers for it, and the plugin file among its assets.
//! - [`source_of`]: what Install from URL takes (`owner/name`, a GitHub address, a file's address).
//! - [`get`]: a request the store makes, through the app's network (which follows no redirect):
//!   https only (http only to the computer itself), each redirect checked, the answer capped.
//! - [`Store`]: the folder an app keeps the store's files in (the list, the downloads, releases and
//!   READMEs as last read, their `ETag`s, and where each plugin installed from the store came
//!   from), reading again what is asked and keeping the last good copy for offline; the download of
//!   a plugin file, checked; and the updates known.
//! - [`readme`]: a README's Markdown, read into blocks of plain words and pictures for the app to
//!   draw.
//! - [`pictures`]: which addresses a picture may be read from, and what it may be.
//!
//! The words shown are each app's (a [`Problem`] is a kind, not words); reading the file as a plugin
//! and installing it are each app's own import.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::app::{FileStorage, Request, Response, Storage};
use crate::format::{App, EXTENSION, EXTENSIONS, valid_app_id};
use crate::package::{MOST_FILE, read_capped};
use crate::text::{repository, sha_digits, shows_plainly, valid_id, valid_version, version_is_older, version_parts};

pub mod pictures;
pub mod readme;

use pictures::Picture;

/// GitHub's API (a repository's newest release) and its files as they are (a README, an app's list).
pub const API: &str = "https://api.github.com";
pub const RAW: &str = "https://raw.githubusercontent.com";
pub const WEB: &str = "https://github.com";
/// The branch of an app's list repository its two files are read from.
pub const LIST_BRANCH: &str = "main";
/// The hosts a download of a listed plugin may be redirected to: GitHub's own.
pub const GITHUB_HOSTS: [&str; 3] = ["github.com", "*.github.com", "*.githubusercontent.com"];

/// The most bytes of the list or its downloads, of a release's answer and of a README.
pub const MOST_LIST: usize = 4 << 20;
pub const MOST_RELEASE: usize = 1 << 20;
pub const MOST_README: usize = 512 << 10;
/// The most entries read of the list.
pub const MOST_ENTRIES: usize = 10_000;
/// The most tags an entry has, and characters in one.
const MOST_TAGS: usize = 8;
const LONGEST_TAG: usize = 24;
/// The most characters of a release's notes kept.
const LONGEST_NOTES: usize = 20_000;
/// The folder of the list's repository holding the plugins kept there, one folder each.
const FOLDERS: &str = "plugins";

/// How old the list kept may be before opening Browse reads it again, and a release before Browse
/// reads it again for updates (seconds).
pub const LIST_AGE: u64 = 60 * 60;
pub const RELEASE_AGE: u64 = 6 * 60 * 60;

/// What went wrong, for each app to say in its own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// No answer came: no network, or the host isn't there (why, for the log).
    Unreachable(String),
    /// Nothing at that address (404): no such repository, release or file.
    NotFound,
    /// GitHub's allowance for apps without an account is spent for now (403 or 429).
    RateLimited,
    /// Another answer than the one asked for.
    Status(u16),
    /// What came back doesn't read (not JSON, or not what it should hold).
    Unreadable,
    /// More than may be read.
    TooBig,
    /// An address that isn't https (http only to the computer itself).
    NotHttps,
    /// Redirected somewhere it may not go.
    Redirected,
    /// What Install from URL was given isn't a repository or a web address.
    NotAnAddress,
    /// The release carries no plugin file.
    NoPluginFile,
    /// The file isn't the size its release says.
    Size,
    /// The file isn't what its release's SHA-256 says.
    Digest,
    /// The file is another plugin than the list (or the one installed) says.
    OtherPlugin,
}

// The list

/// Where a plugin lives on GitHub: a repository of its own, or a folder of the app's list
/// repository (`plugins/<folder>/`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    /// `owner/name`.
    pub repo: String,
    pub folder: Option<String>,
}

impl Home {
    /// The repository `repo`, all of it.
    pub fn of_repo(repo: &str) -> Home {
        Home { repo: repo.to_owned(), folder: None }
    }

    /// Where its files are in the repository, from its top: nothing, or `plugins/<folder>/`.
    pub fn within(&self) -> String {
        self.folder.as_ref().map(|f| format!("{FOLDERS}/{f}/")).unwrap_or_default()
    }

    /// Its page on GitHub, for a browser.
    pub fn web(&self) -> String {
        match &self.folder {
            Some(folder) => format!("{WEB}/{}/tree/HEAD/{FOLDERS}/{folder}", self.repo),
            None => format!("{WEB}/{}", self.repo),
        }
    }

    fn holds_up(&self) -> bool {
        repository(&self.repo) && self.folder.as_deref().is_none_or(valid_folder)
    }

    /// What its files kept go by: `owner/name`, or `owner/name/plugins/folder`, in lower case.
    fn key(&self) -> String {
        format!("{}/{}", self.repo, self.within()).trim_end_matches('/').to_ascii_lowercase()
    }
}

/// Whether `folder` may be the name of a plugin's folder in the list's repository: 1 to 64
/// lower-case letters, digits and `-`, no `-` at an end.
pub fn valid_folder(folder: &str) -> bool {
    !folder.is_empty()
        && folder.len() <= 64
        && !folder.starts_with('-')
        && !folder.ends_with('-')
        && folder.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// One plugin the list holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    /// `owner/name` on GitHub: its author's, or the list's own for a plugin in a folder of it.
    pub repo: String,
    /// Its folder in the list's repository, if it lives there (`folders` in the list).
    pub folder: Option<String>,
    /// Its author's page on GitHub, if known: of whoever its repository is under, or for a plugin in
    /// a folder the entry's `authorUrl`.
    pub author_url: Option<String>,
    /// The apps it runs in, by id.
    pub apps: Vec<String>,
    /// The oldest version of each app it runs on, by app id; `*` for every app it names.
    pub min_app_version: BTreeMap<String, String>,
    pub tags: Vec<String>,
    /// Its place in the list: the later, the more recently listed.
    pub at: usize,
}

impl Entry {
    /// Where it lives.
    pub fn home(&self) -> Home {
        Home { repo: self.repo.clone(), folder: self.folder.clone() }
    }

    /// The oldest version of app `app` it runs on, if it says.
    pub fn needs(&self, app: &str) -> Option<&str> {
        self.min_app_version.get(app).or_else(|| self.min_app_version.get("*")).map(String::as_str)
    }

    /// Whether `app` runs it: the app is one it names, at least the version it needs (an app whose
    /// version isn't one, a build of its own, runs it).
    pub fn runs_in(&self, app: &App) -> bool {
        let named = self.apps.iter().any(|a| a == app.id);
        let new_enough = match (self.needs(app.id).and_then(version_parts), version_parts(&app.version)) {
            (Some(needs), Some(version)) => needs <= version,
            _ => true,
        };
        named && new_enough
    }

    /// Whether `query` finds it: every word of it in its name, author, description, id or tags.
    pub fn matches(&self, query: &str) -> bool {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return true;
        }
        let all = format!("{}\n{}\n{}\n{}\n{}", self.name, self.author, self.description, self.id, self.tags.join(" "))
            .to_lowercase();
        words.iter().all(|word| all.contains(word.as_str()))
    }
}

/// Why an entry was skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NotAnEntry,
    Id,
    Name,
    Author,
    Description,
    Repo,
    Folder,
    Apps,
    MinAppVersion,
    Tags,
    /// Its id is an earlier entry's.
    SameId,
    /// Its repository is an earlier entry's.
    SameRepo,
    /// Its folder is an earlier entry's.
    SameFolder,
    /// Past [`MOST_ENTRIES`].
    TooMany,
}

/// An entry skipped: where it is in the list (counted through the folders' entries, then the
/// repositories'), its id if it has one, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub at: usize,
    pub id: Option<String>,
    pub why: Why,
}

/// The list read: the entries that hold up, in its order, and those skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry {
    pub entries: Vec<Entry>,
    pub skipped: Vec<Skipped>,
}

impl Registry {
    /// The entry of plugin `id`.
    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// The entry whose own repository is `repo` (any case, as GitHub takes it).
    pub fn entry_of_repo(&self, repo: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.folder.is_none() && e.repo.eq_ignore_ascii_case(repo))
    }

    /// The entry of the plugin in the folder `folder` of the list's repository.
    pub fn entry_of_folder(&self, folder: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.folder.as_deref() == Some(folder))
    }
}

/// Text fit to show, of 1 to `most` characters.
fn plain(v: Option<&Value>, most: usize) -> Option<String> {
    let text = v?.as_str()?.trim();
    (!text.is_empty() && shows_plainly(text, most)).then(|| text.to_owned())
}

/// Whether `url` is a page on GitHub: https, there and nowhere else, its path plain.
fn github_page(url: &str) -> bool {
    url.len() <= 200
        && url.strip_prefix(WEB).and_then(|rest| rest.strip_prefix('/')).is_some_and(|path| {
            path.starts_with(|c: char| c.is_ascii_alphanumeric())
                && path.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
        })
}

/// One entry of the list, or why not: of a plugin in a folder of the list's repository `list_repo`,
/// if one is given, else in a repository of its own.
fn entry(v: &Value, at: usize, list_repo: Option<&str>) -> Result<Entry, Why> {
    let v = v.as_object().ok_or(Why::NotAnEntry)?;
    let id = v.get("id").and_then(Value::as_str).filter(|id| valid_id(id) && !App::own_id(id)).ok_or(Why::Id)?;
    let name = plain(v.get("name"), 60).ok_or(Why::Name)?;
    let author = plain(v.get("author"), 60).ok_or(Why::Author)?;
    let description = plain(v.get("description"), 200).ok_or(Why::Description)?;
    let home = match list_repo {
        Some(repo) => {
            let folder = v.get("folder").and_then(Value::as_str).filter(|f| valid_folder(f)).ok_or(Why::Folder)?;
            Home { repo: repo.to_owned(), folder: Some(folder.to_owned()) }
        }
        None => Home::of_repo(v.get("repo").and_then(Value::as_str).filter(|r| repository(r)).ok_or(Why::Repo)?),
    };
    let apps: Vec<String> = match v.get("apps") {
        Some(Value::Array(apps)) if !apps.is_empty() && apps.len() <= 32 => apps
            .iter()
            .map(|a| a.as_str().filter(|a| valid_app_id(a)).map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or(Why::Apps)?,
        _ => return Err(Why::Apps),
    };
    let min_app_version = match v.get("minAppVersion") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::String(version)) if valid_version(version) => [("*".to_owned(), version.clone())].into(),
        Some(Value::Object(by_app)) if by_app.len() <= 32 => by_app
            .iter()
            .map(|(app, version)| {
                let version = version.as_str().filter(|v| valid_version(v) && valid_app_id(app))?;
                Some((app.clone(), version.to_owned()))
            })
            .collect::<Option<_>>()
            .ok_or(Why::MinAppVersion)?,
        Some(_) => return Err(Why::MinAppVersion),
    };
    let tag = |t: &Value| {
        t.as_str()
            .filter(|t| {
                !t.is_empty()
                    && t.len() <= LONGEST_TAG
                    && t.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
            .map(str::to_owned)
    };
    let tags = match v.get("tags") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(tags)) if tags.len() <= MOST_TAGS => {
            tags.iter().map(tag).collect::<Option<_>>().ok_or(Why::Tags)?
        }
        Some(_) => return Err(Why::Tags),
    };
    let Home { repo, folder } = home;
    // (one that isn't a page on GitHub is passed over: the author's name is then only a name)
    let author_url = match folder {
        Some(_) => v.get("authorUrl").and_then(Value::as_str).filter(|url| github_page(url)).map(str::to_owned),
        None => repo.split_once('/').map(|(owner, _)| format!("{WEB}/{owner}")),
    };
    Ok(Entry {
        id: id.to_owned(),
        name,
        author,
        description,
        repo,
        folder,
        author_url,
        apps,
        min_app_version,
        tags,
        at,
    })
}

/// `plugins.json` of the repository `list_repo` read: an object holding `plugins`, each in a
/// repository of its own (or a bare array of them), and `folders`, each in a folder of `list_repo`;
/// each entry checked and those that break a rule skipped, the rest kept in order, the folders'
/// first (an id in both is the folder's). Refused whole only if it isn't JSON of that shape or is
/// over [`MOST_LIST`].
pub fn read_list(bytes: &[u8], list_repo: &str) -> Result<Registry, Problem> {
    if bytes.len() > MOST_LIST {
        return Err(Problem::TooBig);
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|_| Problem::Unreadable)?;
    let items = match &v {
        Value::Array(items) => items,
        Value::Object(o) => o.get("plugins").and_then(Value::as_array).ok_or(Problem::Unreadable)?,
        _ => return Err(Problem::Unreadable),
    };
    let folders = v.get("folders").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut registry = Registry::default();
    let (mut ids, mut homes) = (HashSet::new(), HashSet::new());
    let all = folders.iter().map(|f| (f, Some(list_repo))).chain(items.iter().map(|i| (i, None)));
    for (at, (item, list_repo)) in all.enumerate() {
        let id = item.get("id").and_then(Value::as_str).map(str::to_owned);
        let skip = |why| Skipped { at, id: id.clone(), why };
        if registry.entries.len() >= MOST_ENTRIES {
            registry.skipped.push(skip(Why::TooMany));
            continue;
        }
        match entry(item, at, list_repo) {
            Ok(e) if ids.contains(&e.id) => registry.skipped.push(skip(Why::SameId)),
            Ok(e) if homes.contains(&e.home().key()) => {
                registry.skipped.push(skip(if e.folder.is_some() { Why::SameFolder } else { Why::SameRepo }));
            }
            Ok(e) => {
                ids.insert(e.id.clone());
                homes.insert(e.home().key());
                registry.entries.push(e);
            }
            Err(why) => registry.skipped.push(skip(why)),
        }
    }
    Ok(registry)
}

// The downloads

/// What `stats.json` says of one plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    pub downloads: u64,
    /// Its newest release's version.
    pub latest: Option<String>,
    /// When that came out, as GitHub writes it (`2026-12-01T10:00:00Z`): when it was last updated.
    pub updated: Option<String>,
    /// Its plugin file and its notes, for a plugin in a folder of the list's repository: what is
    /// asked of GitHub for the others.
    pub asset: Option<Asset>,
    pub notes: String,
}

impl Counted {
    /// The newest release of a plugin in a folder, as the list's Action wrote it.
    pub fn release(&self) -> Option<Release> {
        let version = self.latest.clone()?;
        Some(Release { version, published: self.updated.clone(), notes: self.notes.clone(), asset: self.asset.clone() })
    }
}

/// The plugin file a row of `stats.json` gives: its address, size and SHA-256, all three.
fn counted_asset(counted: &Value) -> Option<Asset> {
    let url = counted.get("url")?.as_str().filter(|u| u.len() <= crate::network::LONGEST_URL && allowed(u))?;
    let name = url.rsplit('/').next().filter(|n| crate::format::is_plugin_file(n) && shows_plainly(n, 200))?;
    let size = counted.get("size")?.as_u64().filter(|s| *s > 0)?;
    let sha256 = counted.get("sha256")?.as_str().map(str::to_ascii_lowercase).filter(|d| sha_digits(d))?;
    Some(Asset { name: name.to_owned(), url: url.to_owned(), size, sha256: Some(sha256) })
}

/// `stats.json` read: each plugin's downloads, by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub plugins: BTreeMap<String, Counted>,
    pub updated: Option<String>,
}

/// A time as GitHub writes it (`YYYY-MM-DDTHH:MM:SSZ`, UTC), so they sort as written.
pub fn is_time(text: &str) -> bool {
    let b = text.as_bytes();
    let digits = [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18];
    b.len() == 20
        && digits.iter().all(|&i| b.get(i).is_some_and(u8::is_ascii_digit))
        && [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':'), (19, b'Z')]
            .iter()
            .all(|&(i, c)| b.get(i) == Some(&c))
}

/// A time as GitHub writes it, in seconds since 1970; none if it isn't one.
pub fn seconds_of(time: &str) -> Option<u64> {
    if !is_time(time) {
        return None;
    }
    let number = |from: usize, to: usize| time.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // days since 1970 from a civil date (proleptic Gregorian)
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

/// How long ago something was, in the steps a person reads it in: under 45 seconds is moments;
/// then minutes to 45, hours to 22, days to 26, months to 11, then years (each step's one, "a
/// minute", "a day", below 90 seconds, 90 minutes, 36 hours, 45 days and 548 days).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ago {
    Moments,
    Minutes(u64),
    Hours(u64),
    Days(u64),
    Months(u64),
    Years(u64),
}

/// How long ago `then` was at `now` (seconds since 1970); a time to come reads as moments ago.
pub fn ago(then: u64, now: u64) -> Ago {
    let s = now.saturating_sub(then);
    let rounded = |unit: u64| ((s + unit / 2) / unit).max(1);
    let (minute, hour, day) = (60, 3600, 86_400);
    match s {
        s if s < 45 => Ago::Moments,
        s if s < 90 => Ago::Minutes(1),
        s if s < 45 * minute => Ago::Minutes(rounded(minute)),
        s if s < 90 * minute => Ago::Hours(1),
        s if s < 22 * hour => Ago::Hours(rounded(hour)),
        s if s < 36 * hour => Ago::Days(1),
        s if s < 26 * day => Ago::Days(rounded(day)),
        s if s < 45 * day => Ago::Months(1),
        s if s < 320 * day => Ago::Months(((s as f64 / (30.436_875 * day as f64)).round() as u64).clamp(2, 11)),
        s if s < 548 * day => Ago::Years(1),
        s => Ago::Years(((s as f64 / (365.2425 * day as f64)).round() as u64).max(2)),
    }
}

/// `stats.json` read; what doesn't read is passed over (the whole file: no downloads known).
pub fn read_stats(bytes: &[u8]) -> Stats {
    checked_stats(bytes).unwrap_or_default()
}

/// [`read_stats`], saying when the file isn't one of downloads at all (cut short, or another page
/// in its place): that is never kept.
fn checked_stats(bytes: &[u8]) -> Result<Stats, Problem> {
    if bytes.len() > MOST_LIST {
        return Err(Problem::TooBig);
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|_| Problem::Unreadable)?;
    let plugins = v.get("plugins").and_then(Value::as_object).ok_or(Problem::Unreadable)?;
    let mut stats = Stats {
        updated: v.get("updated").and_then(Value::as_str).filter(|t| is_time(t)).map(str::to_owned),
        ..Stats::default()
    };
    for (id, counted) in plugins.iter().take(MOST_ENTRIES) {
        if !valid_id(id) {
            continue;
        }
        let latest = counted.get("latest").and_then(Value::as_str).and_then(tag_version);
        let updated = counted.get("updated").and_then(Value::as_str).filter(|t| is_time(t)).map(str::to_owned);
        let downloads = counted.get("downloads").and_then(Value::as_u64).unwrap_or(0);
        let notes = counted.get("notes").and_then(Value::as_str);
        let notes = notes.map(|n| shown_text(&n.replace("\r\n", "\n"), LONGEST_NOTES)).unwrap_or_default();
        let asset = counted_asset(counted);
        stats.plugins.insert(id.clone(), Counted { downloads, latest, updated, asset, notes });
    }
    Ok(stats)
}

// Browse

/// A plugin installed in the app: its id and version, and whether its id is one of the app's own
/// plugins (the store has those only from a folder of the app's list repository).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub id: String,
    pub version: String,
    pub apps_own: bool,
}

/// How Browse orders the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    /// The most downloaded first.
    #[default]
    Downloads,
    /// The most recently updated first (its newest release); those never released last.
    Updated,
    /// The most recently listed first (the list's own order, from its end).
    Listed,
    /// By name, A to Z.
    Name,
}

/// Which plugins Browse shows, by whether they are installed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    All,
    Installed,
    NotInstalled,
}

/// What Browse shows of the list: a search, the order, and which by whether they are installed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Browse {
    pub query: String,
    pub sort: Sort,
    /// As [`Show::Installed`], for an app with that switch alone.
    pub installed_only: bool,
    pub show: Show,
    /// The plugins (by id) `show` counts as installed: those that were when the person last came to
    /// the list, so that none comes or goes under their finger; none: those installed now.
    pub installed_then: Option<HashSet<String>>,
}

impl Browse {
    /// Whether the plugin `id`, `installed` now or not, is among those it shows.
    fn shows(&self, id: &str, installed: bool) -> bool {
        let counted = self.installed_then.as_ref().map_or(installed, |then| then.contains(id));
        let wanted = match self.show {
            Show::All => true,
            Show::Installed => counted,
            Show::NotInstalled => !counted,
        };
        wanted && (installed || !self.installed_only)
    }
}

/// A plugin as Browse shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub entry: Entry,
    pub downloads: u64,
    /// When its newest release came out (it was last updated), if known.
    pub updated: Option<String>,
    /// Its newest release's version, if known: the release read, else the downloads file's.
    pub latest: Option<String>,
    /// The version installed, if it is.
    pub installed: Option<String>,
    /// A newer release than the version installed is known.
    pub update: bool,
}

/// What Browse lists: the entries that run in `app` and its version, not of an id of the app's own
/// (unless they live in the app's list repository), found by `browse`'s search (and only those installed, or not, if it says), in its order; each with its
/// downloads and when it was updated (`stats`), the newest version known (`latest`, by id: the
/// releases read, over the downloads file's), and whether it is installed and a newer version is
/// known.
pub fn listings(
    registry: &Registry,
    stats: &Stats,
    latest: &BTreeMap<String, (String, Option<String>)>,
    app: &App,
    installed: &[Installed],
    browse: &Browse,
) -> Vec<Listing> {
    let own: HashSet<&str> = installed.iter().filter(|i| i.apps_own).map(|i| i.id.as_str()).collect();
    let mut shown: Vec<Listing> = registry
        .entries
        .iter()
        .filter(|e| e.runs_in(app) && e.matches(&browse.query))
        .filter(|e| e.folder.is_some() || !own.contains(e.id.as_str()))
        .filter_map(|e| {
            let counted = stats.plugins.get(&e.id);
            let read = latest.get(&e.id);
            let newest = read.map(|(v, _)| v.clone()).or_else(|| counted.and_then(|c| c.latest.clone()));
            let updated = read.and_then(|(_, t)| t.clone()).or_else(|| counted.and_then(|c| c.updated.clone()));
            let here = installed.iter().find(|i| i.id == e.id).map(|i| i.version.clone());
            if !browse.shows(&e.id, here.is_some()) {
                return None;
            }
            let update = matches!((&here, &newest), (Some(here), Some(newest)) if newer(newest, here));
            Some(Listing {
                entry: e.clone(),
                downloads: counted.map_or(0, |c| c.downloads),
                updated,
                latest: newest,
                installed: here,
                update,
            })
        })
        .collect();
    let by_name = |a: &Listing, b: &Listing| {
        a.entry.name.to_lowercase().cmp(&b.entry.name.to_lowercase()).then_with(|| a.entry.id.cmp(&b.entry.id))
    };
    match browse.sort {
        Sort::Downloads => shown.sort_by(|a, b| b.downloads.cmp(&a.downloads).then_with(|| by_name(a, b))),
        Sort::Updated => shown.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| b.entry.at.cmp(&a.entry.at))),
        Sort::Listed => shown.sort_by_key(|a| std::cmp::Reverse(a.entry.at)),
        Sort::Name => shown.sort_by(by_name),
    }
    shown
}

// Versions and updates

/// A release's tag as a version: a leading `v` dropped; none if what's left isn't one.
pub fn tag_version(tag: &str) -> Option<String> {
    let tag = tag.trim();
    let version = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
    (version_parts(version).is_some() && version.len() <= 24 && shows_plainly(version, 24)).then(|| version.to_owned())
}

/// Whether version `latest` is newer than `installed`, by their numbers.
pub fn newer(latest: &str, installed: &str) -> bool {
    version_is_older(installed, latest)
}

/// An update known: plugin `id` is at `installed`, and its repository `repo` has `latest`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub id: String,
    pub installed: String,
    pub latest: String,
    pub repo: String,
}

/// The updates among `installed`: each with a home in `homes` (by id) whose newest version in
/// `latest` (by id) is newer.
pub fn updates(
    installed: &[Installed],
    homes: &BTreeMap<String, Home>,
    latest: &BTreeMap<String, String>,
) -> Vec<Update> {
    installed
        .iter()
        .filter_map(|i| {
            let (home, newest) = (homes.get(&i.id)?, latest.get(&i.id)?);
            newer(newest, &i.version).then(|| Update {
                id: i.id.clone(),
                installed: i.version.clone(),
                latest: newest.clone(),
                repo: home.repo.clone(),
            })
        })
        .collect()
}

// Releases

/// A release's plugin file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Its SHA-256 (lowercase hex), when GitHub gives it.
    pub sha256: Option<String>,
}

/// A repository's newest release, as the store reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Its tag as a version (a leading `v` dropped); the tag itself if it isn't a version.
    pub version: String,
    /// When it came out.
    pub published: Option<String>,
    /// Its notes (Markdown), as plain as they read.
    pub notes: String,
    /// Its plugin file, if it carries one.
    pub asset: Option<Asset>,
}

/// The plugin file among `assets` (GitHub's), for `app`: the first ending `.craft-plugin`, else one
/// ending in this app's older name for it, else in any.
fn plugin_asset(assets: &[Value], app: &App) -> Option<Asset> {
    let read = |a: &Value| {
        let name = a.get("name")?.as_str()?;
        let url = a.get("browser_download_url")?.as_str()?;
        let size = a.get("size").and_then(Value::as_u64).unwrap_or(0);
        let sha256 = a
            .get("digest")
            .and_then(Value::as_str)
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(str::to_ascii_lowercase)
            .filter(|d| sha_digits(d));
        (crate::format::is_plugin_file(name) && allowed(url) && shows_plainly(name, 200)).then(|| Asset {
            name: name.to_owned(),
            url: url.to_owned(),
            size,
            sha256,
        })
    };
    let all: Vec<Asset> = assets.iter().filter_map(read).collect();
    let ends = |asset: &Asset, ext: &str| asset.name.to_ascii_lowercase().ends_with(&format!(".{ext}"));
    let own = format!("{}-plugin", app.id);
    all.iter()
        .find(|a| ends(a, EXTENSION))
        .or_else(|| all.iter().find(|a| EXTENSIONS.contains(&own.as_str()) && ends(a, &own)))
        .or_else(|| all.first())
        .cloned()
}

/// What is shown of a text read from outside: no control characters but line ends and tabs, nor
/// characters that hide or reorder what is around them.
pub fn shown_text(text: &str, most: usize) -> String {
    text.chars()
        .filter(|&c| c == '\n' || c == '\t' || shows_plainly(c.encode_utf8(&mut [0; 4]), 1))
        .take(most)
        .collect()
}

/// A repository's newest release as GitHub answers for it (`releases/latest`), its plugin file
/// chosen for `app`.
pub fn read_release(bytes: &[u8], app: &App) -> Result<Release, Problem> {
    if bytes.len() > MOST_RELEASE {
        return Err(Problem::TooBig);
    }
    let v: Value = serde_json::from_slice(bytes).map_err(|_| Problem::Unreadable)?;
    let tag = v.get("tag_name").and_then(Value::as_str).filter(|t| shows_plainly(t, 64)).ok_or(Problem::Unreadable)?;
    let version = tag_version(tag).unwrap_or_else(|| tag.trim().to_owned());
    let published = v.get("published_at").and_then(Value::as_str).filter(|t| is_time(t)).map(str::to_owned);
    let notes = v.get("body").and_then(Value::as_str).map(|n| shown_text(&n.replace("\r\n", "\n"), LONGEST_NOTES));
    let assets = v.get("assets").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    Ok(Release { version, published, notes: notes.unwrap_or_default(), asset: plugin_asset(assets, app) })
}

/// Where a repository's newest release is read, and its README.
pub fn release_url(api: &str, repo: &str) -> String {
    format!("{api}/repos/{repo}/releases/latest")
}

pub fn readme_url(raw: &str, home: &Home) -> String {
    format!("{raw}/{}/HEAD/{}README.md", home.repo, home.within())
}

// Install from URL

/// Where a plugin file comes from: what Install from URL was given, or a listed plugin's home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Plugin `id`, in the folder `folder` of the list's repository: its newest release there.
    Folder { id: String, folder: String },
    /// A GitHub repository, `owner/name`: its newest release.
    Repo(String),
    /// A plugin file's address.
    File(String),
}

/// What `text` has after GitHub's address, if it is one.
fn on_github(text: &str) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    ["https://github.com/", "http://github.com/", "https://www.github.com/", "github.com/", "www.github.com/"]
        .iter()
        .find_map(|start| lower.starts_with(start).then(|| text.get(start.len()..)).flatten())
}

/// The folder of the list's repository `list_repo` that `text`, a GitHub address, is of or inside
/// (`https://github.com/owner/name/tree/main/plugins/folder`), if it is.
pub fn folder_of(text: &str, list_repo: &str) -> Option<String> {
    let parts: Vec<&str> = on_github(text.trim())?.split(['?', '#']).next()?.split('/').collect();
    match parts.as_slice() {
        [owner, name, "tree" | "blob", _, FOLDERS, folder, ..]
            if format!("{owner}/{name}").eq_ignore_ascii_case(list_repo) && valid_folder(folder) =>
        {
            Some((*folder).to_owned())
        }
        _ => None,
    }
}

/// What `text` names: `owner/name`, a GitHub repository's address (anything after its name passed
/// over; a release asset's address is a file's), or the address of a file (https, or http to the
/// computer itself).
pub fn source_of(text: &str) -> Result<Source, Problem> {
    let text = text.trim();
    if text.is_empty() || text.len() > crate::network::LONGEST_URL || text.chars().any(char::is_whitespace) {
        return Err(Problem::NotAnAddress);
    }
    if let Some(path) = on_github(text) {
        let parts: Vec<&str> = path.split(['/', '?', '#']).collect();
        let (owner, name) = match parts.as_slice() {
            [owner, name, ..] => (*owner, name.strip_suffix(".git").unwrap_or(name)),
            _ => return Err(Problem::NotAnAddress),
        };
        let repo = format!("{owner}/{name}");
        if !repository(&repo) {
            return Err(Problem::NotAnAddress);
        }
        return Ok(match parts.get(2..4) {
            Some(["releases", "download"]) => Source::File(format!("https://github.com/{path}")),
            _ => Source::Repo(repo),
        });
    }
    // `owner/name`: a GitHub account's name is letters, digits and `-`
    let account = text.split('/').next().is_some_and(|o| o.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    if repository(text) && account {
        return Ok(Source::Repo(text.to_owned()));
    }
    if crate::network::host_of(text).is_none() {
        return Err(Problem::NotAnAddress);
    }
    if !allowed(text) {
        return Err(Problem::NotHttps);
    }
    Ok(Source::File(text.to_owned()))
}

// The network

/// Whether the store may read `url`: https, or http to the computer itself (an author serving the
/// plugin they're writing).
pub fn allowed(url: &str) -> bool {
    let lower = url.get(..8).map(str::to_ascii_lowercase).unwrap_or_default();
    let host = crate::network::host_of(url);
    let here = host.as_deref().is_some_and(|h| matches!(h, "localhost" | "127.0.0.1" | "::1"));
    host.is_some() && (lower.starts_with("https://") || (lower.starts_with("http://") && here))
}

/// An answer the store read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Got {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Got {
    /// Header `name`'s value (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The problem its status is, if it isn't `ok` (or 304, which a caller asking with an `ETag`
    /// handles first).
    fn checked(self, ok: u16) -> Result<Got, Problem> {
        match self.status {
            s if s == ok => Ok(self),
            404 | 410 => Err(Problem::NotFound),
            403 if self.header("x-ratelimit-remaining") == Some("0") => Err(Problem::RateLimited),
            429 => Err(Problem::RateLimited),
            s => Err(Problem::Status(s)),
        }
    }
}

/// The app's way to the network: a request made whole, following no redirect.
pub type Fetch<'a> = &'a dyn Fn(Request) -> Response;

/// `url` read through `fetch` with `headers` besides the store's own (who asks), each redirect
/// followed only to an address [`allowed`] and in `hosts` (none: any), the answer at most `most`
/// bytes. What isn't an answer (none came, a redirect refused) is a problem; any status is an
/// answer.
pub fn get(
    app: &App,
    url: &str,
    headers: &[(&str, &str)],
    hosts: &[String],
    most: usize,
    fetch: Fetch,
) -> Result<Got, Problem> {
    if !allowed(url) {
        return Err(Problem::NotHttps);
    }
    let mut asked = vec![("User-Agent".to_owned(), format!("{}/{} craft-plugin-store", app.id, app.version))];
    asked.extend(
        headers
            .iter()
            .filter(|(_, v)| !v.chars().any(char::is_control))
            .map(|(n, v)| ((*n).to_owned(), (*v).to_owned())),
    );
    let request = Request { method: "GET".to_owned(), url: url.to_owned(), headers: asked, body: Vec::new() };
    let refused = std::cell::Cell::new(false);
    let followed = crate::network::follow(hosts, request, |request| {
        if allowed(&request.url) {
            fetch(request)
        } else {
            refused.set(true);
            Response { error: Some("not https".to_owned()), ..Response::default() }
        }
    });
    let response = followed.response;
    if refused.get() {
        return Err(Problem::NotHttps);
    }
    if let Some(error) = response.error {
        return Err(if response.status == 0 { Problem::Unreachable(error) } else { Problem::Redirected });
    }
    if response.body.len() > most {
        return Err(Problem::TooBig);
    }
    Ok(Got { status: response.status, headers: response.headers, body: response.body })
}

// The store's folder

/// Where the list kept in the repository `repo` (`owner/name`) is read through `raw` (GitHub's
/// files as they are), on its [`LIST_BRANCH`]; and its downloads.
pub fn list_url(raw: &str, repo: &str) -> String {
    format!("{raw}/{repo}/{LIST_BRANCH}/plugins.json")
}

pub fn stats_url(raw: &str, repo: &str) -> String {
    format!("{raw}/{repo}/{LIST_BRANCH}/stats.json")
}

/// Where the store reads from: the list, its downloads, GitHub's API and files, and the hosts a
/// listed plugin's download may be redirected to. Each app reads a list of its own, kept in a
/// repository of its own ([`Sources::github`]); other sources are for tests and a list of one's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    /// The list's repository (`owner/name`), whose folders hold the plugins of `folders`.
    pub repo: String,
    pub list: String,
    pub stats: String,
    pub api: String,
    pub raw: String,
    /// GitHub's site, where a release's files are.
    pub web: String,
    pub hosts: Vec<String>,
}

impl Sources {
    /// GitHub's, the list and its downloads read from the app's list repository `repo`
    /// (`owner/name`).
    pub fn github(repo: &str) -> Sources {
        Sources {
            repo: repo.to_owned(),
            list: list_url(RAW, repo),
            stats: stats_url(RAW, repo),
            api: API.to_owned(),
            raw: RAW.to_owned(),
            web: WEB.to_owned(),
            hosts: GITHUB_HOSTS.iter().map(|h| (*h).to_owned()).collect(),
        }
    }
}

/// When something was last read, and its `ETag`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Read {
    #[serde(default)]
    at: u64,
    #[serde(default)]
    etag: Option<String>,
}

/// Where a plugin installed from the store came from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// Its repository, when it came from one: its updates come from there.
    #[serde(default)]
    pub repo: Option<String>,
    /// Its folder there, when it came from one of the list's repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The file's address.
    pub url: String,
    /// The release's version, when it came from one.
    #[serde(default)]
    pub version: Option<String>,
    /// The file's SHA-256.
    pub sha256: String,
    /// Whether it came from a repository on the list.
    #[serde(default)]
    pub listed: bool,
}

impl Origin {
    /// Where it lives, when it came from a repository.
    fn home(&self) -> Option<Home> {
        self.repo.as_ref().map(|repo| Home { repo: repo.clone(), folder: self.folder.clone() })
    }
}

/// `state.json`: when each file was read, and where each plugin installed from the store came from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    list: Read,
    #[serde(default)]
    stats: Read,
    #[serde(default)]
    releases: BTreeMap<String, Read>,
    #[serde(default)]
    readmes: BTreeMap<String, Read>,
    #[serde(default)]
    pictures: BTreeMap<String, Read>,
    #[serde(default)]
    origins: BTreeMap<String, Origin>,
    /// The order Browse was last shown in.
    #[serde(default)]
    sort: Sort,
}

/// What a file read again came to: its bytes and `ETag` when it changed, none when it didn't.
type Changed = Option<(Vec<u8>, Option<String>)>;

const STATE: &str = "state.json";
const LIST: &str = "plugins.json";
const STATS: &str = "stats.json";
const RELEASES: &str = "releases";
const READMES: &str = "readmes";
const PICTURES: &str = "pictures";

/// The list and its downloads as kept, and when the list was last read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalogue {
    pub registry: Registry,
    pub stats: Stats,
    /// When the list was last read (seconds since 1970), 0 if never.
    pub read_at: u64,
}

impl Catalogue {
    /// The newest release of a plugin in a folder of the list's repository, from the downloads file;
    /// none for one in a repository of its own ([`Store::release`] asks GitHub for it).
    pub fn folder_release(&self, entry: &Entry) -> Option<Release> {
        entry.folder.as_ref()?;
        self.stats.plugins.get(&entry.id)?.release()
    }
}

/// The list after reading it again: the copy now kept (none if there never was one), and what went
/// wrong if it couldn't be read (the copy kept is then the last good one).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refreshed {
    pub catalogue: Option<Catalogue>,
    pub problem: Option<Problem>,
}

/// A plugin file downloaded and checked (its size and SHA-256), not yet read as a plugin: where it
/// came from, and the id it must have, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub bytes: Vec<u8>,
    pub origin: Origin,
    pub expect: Option<String>,
}

impl Download {
    /// The file read as a plugin by the app: whether `id`, its manifest's, is the one expected.
    pub fn check_id(&self, id: &str) -> Result<(), Problem> {
        match &self.expect {
            Some(expect) if expect != id => Err(Problem::OtherPlugin),
            _ => Ok(()),
        }
    }
}

/// The seconds since 1970, now.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A name for the file kept of `key` (a repository or a folder of one in lower case, or a picture's
/// address): the first 16 hex digits of its SHA-256.
fn kept_name(key: &str, ext: &str) -> String {
    let sha = crate::digest::sha256(key.as_bytes());
    format!("{}.{ext}", sha.get(..16).unwrap_or(&sha))
}

/// The store's folder in an app (each app's own: the app gives where), and where it reads from.
pub struct Store {
    folder: PathBuf,
    app: App,
    sources: Sources,
    storage: Box<dyn Storage>,
    /// Held while `state.json` is read, changed and written again.
    state: Mutex<()>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").field("folder", &self.folder).field("app", &self.app.id).finish_non_exhaustive()
    }
}

impl Store {
    /// The store kept in `folder` for `app`, reading from `sources`: the app's own list on GitHub
    /// ([`Sources::github`] with its list repository), or a test's.
    pub fn new(folder: impl Into<PathBuf>, app: App, sources: Sources) -> Store {
        Store { folder: folder.into(), app, sources, storage: Box::new(FileStorage), state: Mutex::new(()) }
    }

    /// The app it is for.
    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    fn read_state(&self) -> State {
        read_capped(&self.folder.join(STATE), MOST_LIST)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// `state.json` changed by `change`, written whole; left as it is while it can't be read (where
    /// each plugin came from is in it), one that is damaged put aside.
    fn change_state(&self, change: impl FnOnce(&mut State)) {
        let _held = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut state: State = match crate::kept::to_change(&self.folder.join(STATE), MOST_LIST) {
            Ok(state) => state,
            Err(e) => {
                log::warn!("the plugin store's notes can't be read, so they stay as they are: {e}");
                return;
            }
        };
        change(&mut state);
        if let Ok(bytes) = serde_json::to_vec_pretty(&state) {
            let written = self.storage.write_whole(&self.folder.join(STATE), &bytes);
            if let Err(e) = written {
                log::warn!("the plugin store's notes couldn't be written: {e}");
            }
        }
    }

    fn keep(&self, path: &Path, bytes: &[u8]) -> bool {
        match self.storage.write_whole(path, bytes) {
            Ok(()) => true,
            Err(e) => {
                log::warn!("the plugin store couldn't keep {}: {e}", path.display());
                false
            }
        }
    }

    /// The list and its downloads as kept; none if the list was never read.
    pub fn kept(&self) -> Option<Catalogue> {
        let registry =
            read_capped(&self.folder.join(LIST), MOST_LIST).and_then(|b| read_list(&b, &self.sources.repo).ok())?;
        Some(Catalogue { registry, stats: self.kept_stats(), read_at: self.read_state().list.at })
    }

    fn kept_stats(&self) -> Stats {
        read_capped(&self.folder.join(STATS), MOST_LIST).map(|b| read_stats(&b)).unwrap_or_default()
    }

    /// The downloads file read again (asking with its `ETag`): a plugin in a folder has its newest
    /// release in it. None if it hasn't changed, or couldn't be read: one that doesn't read never
    /// replaces the copy kept.
    pub fn stats_again(&self, now: u64, fetch: Fetch) -> Option<Stats> {
        // a copy kept that doesn't read is asked for whole: its ETag would be answered 304 for good
        let kept = read_capped(&self.folder.join(STATS), MOST_LIST).is_some_and(|b| checked_stats(&b).is_ok());
        let read = if kept { self.read_state().stats } else { Read::default() };
        let again = self
            .read_again(&self.sources.stats, &read, fetch)
            .and_then(|changed| changed.map(|(bytes, etag)| Ok((checked_stats(&bytes)?, bytes, etag))).transpose());
        match again {
            Ok(Some((stats, bytes, etag))) => {
                if self.keep(&self.folder.join(STATS), &bytes) {
                    self.change_state(|s| s.stats = Read { at: now, etag });
                }
                Some(stats)
            }
            Ok(None) => {
                self.change_state(|s| s.stats.at = now);
                None
            }
            Err(problem) => {
                log::info!("the plugin store's downloads weren't read: {problem:?}");
                None
            }
        }
    }

    /// One of the list's two files read again, asking with its `ETag`: the bytes when it changed,
    /// none when it didn't.
    fn read_again(&self, url: &str, read: &Read, fetch: Fetch) -> Result<Changed, Problem> {
        let etag = read.etag.clone().unwrap_or_default();
        let asking: Vec<(&str, &str)> =
            if etag.is_empty() { Vec::new() } else { vec![("If-None-Match", etag.as_str())] };
        let got = get(&self.app, url, &asking, &[], MOST_LIST, fetch)?;
        if got.status == 304 {
            return Ok(None);
        }
        let got = got.checked(200)?;
        let etag = got.header("etag").filter(|e| e.len() <= 200).map(str::to_owned);
        Ok(Some((got.body, etag)))
    }

    /// The list read again, unless `force` is false and the copy kept is under [`LIST_AGE`] old at
    /// `now`; its downloads too, whose failing goes unsaid. A list that doesn't read never replaces
    /// the copy kept. What is kept comes back either way.
    pub fn refresh(&self, now: u64, force: bool, fetch: Fetch) -> Refreshed {
        let state = self.read_state();
        let fresh = state.list.at > 0 && now >= state.list.at && now - state.list.at < LIST_AGE;
        let kept = self.kept();
        if !force && fresh && kept.is_some() {
            return Refreshed { catalogue: kept, problem: None };
        }
        // an ETag with no copy kept would be answered 304 with nothing to show
        let list_read = if kept.is_some() { state.list.clone() } else { Read::default() };
        let registry = match self.read_again(&self.sources.list, &list_read, fetch) {
            Ok(Some((bytes, etag))) => read_list(&bytes, &self.sources.repo).map(|registry| {
                if self.keep(&self.folder.join(LIST), &bytes) {
                    self.change_state(|s| s.list = Read { at: now, etag });
                }
                Some(registry)
            }),
            Ok(None) => {
                self.change_state(|s| s.list.at = now);
                Ok(None)
            }
            Err(problem) => Err(problem),
        };
        let registry = match registry {
            Ok(registry) => registry,
            Err(problem) => return Refreshed { catalogue: kept, problem: Some(problem) },
        };
        let stats = self.stats_again(now, fetch);
        // what was read, though it couldn't be kept; else the copy kept
        let (kept_registry, kept_stats) = kept.map(|k| (Some(k.registry), k.stats)).unwrap_or_default();
        let Some(registry) = registry.or(kept_registry) else {
            return Refreshed { catalogue: None, problem: Some(Problem::Unreadable) };
        };
        let catalogue = Catalogue { registry, stats: stats.unwrap_or(kept_stats), read_at: now };
        Refreshed { catalogue: Some(catalogue), problem: None }
    }

    /// The release of `repo` as last read; none if it never was.
    pub fn kept_release(&self, repo: &str) -> Option<Release> {
        let path = self.folder.join(RELEASES).join(kept_name(&repo.to_ascii_lowercase(), "json"));
        read_capped(&path, MOST_RELEASE).and_then(|b| read_release(&b, &self.app).ok())
    }

    /// The newest release of `repo`, read again unless the copy kept is under `most_age` seconds
    /// old at `now` (0: always read). If it can't be read, the copy kept, unless `fresh_only`.
    pub fn release(
        &self,
        repo: &str,
        now: u64,
        most_age: u64,
        fresh_only: bool,
        fetch: Fetch,
    ) -> Result<Release, Problem> {
        if !repository(repo) {
            return Err(Problem::NotAnAddress);
        }
        let key = repo.to_ascii_lowercase();
        let path = self.folder.join(RELEASES).join(kept_name(&repo.to_ascii_lowercase(), "json"));
        let read = self.read_state().releases.get(&key).cloned().unwrap_or_default();
        let kept = self.kept_release(repo);
        if most_age > 0 && kept.is_some() && read.at <= now && now - read.at < most_age {
            return kept.ok_or(Problem::NotFound);
        }
        let etag = read.etag.clone().filter(|_| kept.is_some()).unwrap_or_default();
        let asking: Vec<(&str, &str)> = [("Accept", "application/vnd.github+json")]
            .into_iter()
            .chain((!etag.is_empty()).then_some(("If-None-Match", etag.as_str())))
            .collect();
        let url = release_url(&self.sources.api, repo);
        let answer = get(&self.app, &url, &asking, &[], MOST_RELEASE, fetch).and_then(|got| {
            if got.status == 304 {
                return kept.clone().map(|r| (r, None)).ok_or(Problem::Unreadable);
            }
            let got = got.checked(200)?;
            let release = read_release(&got.body, &self.app)?;
            let etag = got.header("etag").filter(|e| e.len() <= 200).map(str::to_owned);
            Ok((release, Some((got.body, etag))))
        });
        match answer {
            Ok((release, changed)) => {
                if let Some((bytes, etag)) = changed {
                    let kept = self.keep(&path, &bytes);
                    self.change_state(|s| {
                        s.releases.insert(key, Read { at: now, etag: etag.filter(|_| kept) });
                    });
                } else {
                    self.change_state(|s| s.releases.entry(key).or_default().at = now);
                }
                Ok(release)
            }
            Err(problem) if fresh_only => Err(problem),
            Err(problem) => kept.ok_or(problem),
        }
    }

    /// The README of the plugin at `home` as last read.
    pub fn kept_readme(&self, home: &Home) -> Option<String> {
        let path = self.folder.join(READMES).join(kept_name(&home.key(), "md"));
        read_capped(&path, MOST_README)
            .map(|b| shown_text(&String::from_utf8_lossy(&b).replace("\r\n", "\n"), MOST_README))
    }

    /// The README of the plugin at `home`, read again (asking with its `ETag`); the copy kept if it
    /// can't be.
    pub fn readme(&self, home: &Home, now: u64, fetch: Fetch) -> Result<String, Problem> {
        if !home.holds_up() {
            return Err(Problem::NotAnAddress);
        }
        let key = home.key();
        let kept = self.kept_readme(home);
        let read = self.read_state().readmes.get(&key).cloned().filter(|_| kept.is_some()).unwrap_or_default();
        let etag = read.etag.unwrap_or_default();
        let asking: Vec<(&str, &str)> =
            if etag.is_empty() { Vec::new() } else { vec![("If-None-Match", etag.as_str())] };
        let url = readme_url(&self.sources.raw, home);
        let answer = get(&self.app, &url, &asking, &self.sources.hosts, MOST_README, fetch).and_then(|got| {
            if got.status == 304 {
                return Ok(None);
            }
            let got = got.checked(200)?;
            let etag = got.header("etag").filter(|e| e.len() <= 200).map(str::to_owned);
            Ok(Some((got.body, etag)))
        });
        match answer {
            Ok(Some((bytes, etag))) => {
                let path = self.folder.join(READMES).join(kept_name(&key, "md"));
                let kept = self.keep(&path, &bytes);
                self.change_state(|s| {
                    s.readmes.insert(key, Read { at: now, etag: etag.filter(|_| kept) });
                });
                Ok(shown_text(&String::from_utf8_lossy(&bytes).replace("\r\n", "\n"), MOST_README))
            }
            Ok(None) => kept.ok_or(Problem::Unreadable),
            Err(problem) => kept.ok_or(problem),
        }
    }

    /// The picture at `address` ([`pictures::address`]) as last read.
    pub fn kept_picture(&self, address: &str) -> Option<Picture> {
        let bytes = read_capped(&self.folder.join(PICTURES).join(kept_name(address, "img")), pictures::MOST_PICTURE)?;
        Picture::read(bytes).ok()
    }

    /// The picture at `address`, as kept if that was read in the last day; else read again (asking
    /// with its `ETag`), only from GitHub's hosts, and checked to be one; the copy kept if it can't
    /// be.
    pub fn picture(&self, address: &str, now: u64, fetch: Fetch) -> Result<Picture, Problem> {
        if !pictures::is_address(address) {
            return Err(Problem::NotAnAddress);
        }
        let kept = self.kept_picture(address);
        let read = self.read_state().pictures.get(address).cloned().filter(|_| kept.is_some()).unwrap_or_default();
        let fresh = read.at <= now && now - read.at < pictures::PICTURE_AGE;
        if let Some(kept) = kept.clone().filter(|_| fresh) {
            return Ok(kept);
        }
        let etag = read.etag.unwrap_or_default();
        let asking: Vec<(&str, &str)> =
            if etag.is_empty() { Vec::new() } else { vec![("If-None-Match", etag.as_str())] };
        let url = format!("{}/{address}", self.sources.raw);
        let answer =
            get(&self.app, &url, &asking, &self.sources.hosts, pictures::MOST_PICTURE, fetch).and_then(|got| {
                if got.status == 304 {
                    return Ok(None);
                }
                let got = got.checked(200)?;
                let etag = got.header("etag").filter(|e| e.len() <= 200).map(str::to_owned);
                Ok(Some((Picture::read(got.body)?, etag)))
            });
        match answer {
            Ok(Some((picture, etag))) => {
                if self.keep(&self.folder.join(PICTURES).join(kept_name(address, "img")), &picture.bytes) {
                    self.change_state(|s| {
                        s.pictures.insert(address.to_owned(), Read { at: now, etag });
                        self.drop_old_pictures(&mut s.pictures);
                    });
                }
                Ok(picture)
            }
            Ok(None) => {
                self.change_state(|s| s.pictures.entry(address.to_owned()).or_default().at = now);
                kept.ok_or(Problem::Unreadable)
            }
            Err(problem) => kept.ok_or(problem),
        }
    }

    /// The pictures kept brought under [`pictures::MOST_KEPT`] bytes: those no longer noted go, then
    /// those read longest ago.
    fn drop_old_pictures(&self, noted: &mut BTreeMap<String, Read>) {
        let names: BTreeMap<String, String> = noted.keys().map(|a| (kept_name(a, "img"), a.clone())).collect();
        let mut files: Vec<(u64, u64, PathBuf, Option<String>)> = Vec::new();
        for file in std::fs::read_dir(self.folder.join(PICTURES)).into_iter().flatten().flatten() {
            let address = file.file_name().to_str().and_then(|n| names.get(n)).cloned();
            let at = address.as_ref().and_then(|a| noted.get(a)).map_or(0, |r| r.at);
            files.push((at, file.metadata().map_or(0, |m| m.len()), file.path(), address));
        }
        files.sort();
        let mut kept: u64 = files.iter().map(|f| f.1).sum();
        for (_, size, path, address) in files {
            if kept <= pictures::MOST_KEPT && address.is_some() {
                continue;
            }
            if std::fs::remove_file(&path).is_ok() {
                kept = kept.saturating_sub(size);
                if let Some(address) = address {
                    noted.remove(&address);
                }
            }
        }
    }

    /// The plugin file `source` names, downloaded and checked: a repository's newest release (read
    /// fresh) and its plugin file, a folder's (from the downloads file, read again), or a file's
    /// address. Its size is at most an import's and, from a release, the size and SHA-256 the
    /// release gives; from a repository on the list (`listed`, as the app read it) or the list's
    /// own, every redirect only to GitHub's hosts. `expect` is the id the file must
    /// have, once the app reads it ([`Download::check_id`]).
    pub fn download(
        &self,
        source: &Source,
        expect: Option<&str>,
        listed: bool,
        now: u64,
        fetch: Fetch,
    ) -> Result<Download, Problem> {
        let (url, asset, home, version) = match source {
            Source::Folder { id, folder } => {
                let stats = self.stats_again(now, fetch).unwrap_or_else(|| self.kept_stats());
                let release = stats.plugins.get(id).and_then(Counted::release);
                let release = release.ok_or(Problem::NoPluginFile)?;
                // a release of the list's own repository, and of no other
                let from = format!("{}/{}/releases/download/", self.sources.web, self.sources.repo);
                let asset = release.asset.filter(|a| a.url.starts_with(&from)).ok_or(Problem::NoPluginFile)?;
                let home = Home { repo: self.sources.repo.clone(), folder: Some(folder.clone()) };
                (asset.url.clone(), Some(asset), Some(home), Some(release.version))
            }
            Source::Repo(repo) => {
                let release = self.release(repo, now, 0, true, fetch)?;
                let asset = release.asset.ok_or(Problem::NoPluginFile)?;
                (asset.url.clone(), Some(asset), Some(Home::of_repo(repo)), Some(release.version))
            }
            Source::File(url) => (url.clone(), None, None, None),
        };
        let listed = listed || matches!(source, Source::Folder { .. });
        let hosts: &[String] = if listed { &self.sources.hosts } else { &[] };
        let got =
            get(&self.app, &url, &[("Accept", "application/octet-stream")], hosts, MOST_FILE, fetch)?.checked(200)?;
        if let Some(asset) = &asset
            && asset.size > 0
            && asset.size != got.body.len() as u64
        {
            return Err(Problem::Size);
        }
        let sha256 = crate::digest::sha256(&got.body);
        if asset.as_ref().and_then(|a| a.sha256.as_deref()).is_some_and(|expected| expected != sha256) {
            return Err(Problem::Digest);
        }
        let (repo, folder) = home.map(|h| (Some(h.repo), h.folder)).unwrap_or_default();
        Ok(Download {
            bytes: got.body,
            origin: Origin { repo, folder, url, version, sha256, listed },
            expect: expect.map(str::to_owned),
        })
    }

    /// Plugin `id` installed from `origin`: noted, for its updates.
    pub fn installed(&self, id: &str, origin: Origin) {
        self.change_state(|s| {
            s.origins.insert(id.to_owned(), origin);
        });
    }

    /// Plugin `id` removed: where it came from forgotten.
    pub fn forget(&self, id: &str) {
        if self.read_state().origins.contains_key(id) {
            self.change_state(|s| {
                s.origins.remove(id);
            });
        }
    }

    /// Where plugin `id` came from, if it came from the store.
    pub fn origin(&self, id: &str) -> Option<Origin> {
        self.read_state().origins.get(id).cloned()
    }

    /// Where each of `installed` gets updates from, by id: where it came from, else its entry's home
    /// in the list; for one of the app's own, only a folder of the app's list repository.
    pub fn update_homes(&self, catalogue: Option<&Catalogue>, installed: &[Installed]) -> BTreeMap<String, Home> {
        let origins = self.read_state().origins;
        installed
            .iter()
            .filter_map(|i| {
                let may = |home: &Home| !i.apps_own || home.folder.is_some();
                let from = origins.get(&i.id).and_then(Origin::home).filter(may);
                let listed = || catalogue.and_then(|c| c.registry.entry(&i.id)).map(Entry::home).filter(may);
                Some((i.id.clone(), from.or_else(listed)?))
            })
            .collect()
    }

    /// The newest version known of the plugin at each of `homes` (by id): its release as kept, else
    /// (and always for one in a folder) the downloads file's.
    fn latest_known(&self, catalogue: Option<&Catalogue>, homes: &BTreeMap<String, Home>) -> BTreeMap<String, String> {
        homes
            .iter()
            .filter_map(|(id, home)| {
                let release = home.folder.is_none().then(|| self.kept_release(&home.repo)).flatten().map(|r| r.version);
                let counted = || catalogue.and_then(|c| c.stats.plugins.get(id)).and_then(|c| c.latest.clone());
                Some((id.clone(), release.or_else(counted)?))
            })
            .collect()
    }

    /// The updates known without reading anything: from the releases kept and the downloads file.
    pub fn kept_updates(&self, catalogue: Option<&Catalogue>, installed: &[Installed]) -> Vec<Update> {
        let homes = self.update_homes(catalogue, installed);
        updates(installed, &homes, &self.latest_known(catalogue, &homes))
    }

    /// The updates, each installed plugin's release read again where the copy kept is over
    /// `most_age` seconds old at `now`; one that can't be read goes by what is kept. One in a folder
    /// goes by the downloads file, read with the list ([`Store::refresh`]): nothing is asked for it.
    pub fn check_updates(
        &self,
        catalogue: Option<&Catalogue>,
        installed: &[Installed],
        now: u64,
        most_age: u64,
        fetch: Fetch,
    ) -> Vec<Update> {
        let homes = self.update_homes(catalogue, installed);
        let mut seen = HashSet::new();
        for repo in homes.values().filter(|h| h.folder.is_none()).map(|h| &h.repo) {
            if seen.insert(repo.to_ascii_lowercase())
                && let Err(problem) = self.release(repo, now, most_age.max(1), false, fetch)
            {
                log::info!("the plugin store couldn't read {repo}'s release: {problem:?}");
            }
        }
        updates(installed, &homes, &self.latest_known(catalogue, &homes))
    }

    /// What Browse lists from `catalogue` (see [`listings`]), the newest versions known (and when
    /// they came out) from the releases kept.
    pub fn listings(&self, catalogue: &Catalogue, installed: &[Installed], browse: &Browse) -> Vec<Listing> {
        // (only an installed plugin's is needed: whether it has an update)
        let latest: BTreeMap<String, (String, Option<String>)> = catalogue
            .registry
            .entries
            .iter()
            .filter(|e| e.folder.is_none() && installed.iter().any(|i| i.id == e.id))
            .filter_map(|e| self.kept_release(&e.repo).map(|r| (e.id.clone(), (r.version, r.published))))
            .collect();
        listings(&catalogue.registry, &catalogue.stats, &latest, &self.app, installed, browse)
    }

    /// The order Browse was last shown in, kept between runs.
    pub fn sort(&self) -> Sort {
        self.read_state().sort
    }

    /// Browse shown in the order `sort`: kept for the next run.
    pub fn set_sort(&self, sort: Sort) {
        if self.read_state().sort != sort {
            self.change_state(|s| s.sort = sort);
        }
    }
}

#[cfg(test)]
mod tests;
