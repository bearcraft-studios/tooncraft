//! The plugin store on the Plugins page (`docs/plugins.md`): Browse's list, a plugin's page,
//! Install, Update and Install from URL, in the app's words, over the shared store
//! (`craft_plugin_host::registry`). A download is offered on the import screen a file gets
//! ([`PluginOffer`]: what it can do, Restricted mode's note) and installed as an import is, off.
//!
//! The calls that read the network wait for it: an interface makes them off its own thread. The rest
//! read what is kept, and are quick.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use craft_plugin_host::app::{Request, Response};
use craft_plugin_host::registry::{
    self as shared, Ago, Browse, Catalogue, Download, Entry, Home, Installed, Listing, Problem, Release, Sort, Source,
    Store, Update, readme,
};

use super::{PluginHeader, PluginOffer, PluginRequest, PluginResponse, Plugins, package};

/// ToonCraft's plugin list: a GitHub repository of its own (every app reads its own list), holding
/// `plugins.json` and `stats.json` on its `main` branch, and the plugins kept in it, a folder each.
pub(crate) const REGISTRY_REPO: &str = "bearcraft-studios/tooncraft-plugins";

/// Where the store reads from: ToonCraft's list on GitHub.
pub(crate) fn sources() -> shared::Sources {
    shared::Sources::github(REGISTRY_REPO)
}

/// The app's way to the network for the store: a request made whole, following no redirect (the
/// store follows those it may). Android's is the one plugins' requests go through; the desktop's
/// runs `curl`.
#[uniffi::export(with_foreign)]
pub trait RegistryNetwork: Send + Sync {
    fn fetch(&self, request: PluginRequest) -> PluginResponse;
}

/// How Browse orders the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum RegistrySort {
    /// The most downloaded first.
    #[default]
    Downloads,
    /// The most recently updated first.
    Updated,
    /// The most recently listed first.
    Listed,
    /// By name, A to Z.
    Name,
}

impl From<RegistrySort> for Sort {
    fn from(sort: RegistrySort) -> Sort {
        match sort {
            RegistrySort::Downloads => Sort::Downloads,
            RegistrySort::Updated => Sort::Updated,
            RegistrySort::Listed => Sort::Listed,
            RegistrySort::Name => Sort::Name,
        }
    }
}

impl From<Sort> for RegistrySort {
    fn from(sort: Sort) -> RegistrySort {
        match sort {
            Sort::Downloads => RegistrySort::Downloads,
            Sort::Updated => RegistrySort::Updated,
            Sort::Listed => RegistrySort::Listed,
            Sort::Name => RegistrySort::Name,
        }
    }
}

/// What Browse's sort choices are called, in their order.
#[uniffi::export]
pub fn registry_sort_names() -> Vec<String> {
    vec!["Most downloaded".to_owned(), "Recently updated".to_owned(), "Recently listed".to_owned(), "Name".to_owned()]
}

/// A plugin's card in Browse.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RegistryCard {
    pub id: String,
    pub name: String,
    pub author: String,
    /// "By Jane Doe".
    pub author_line: String,
    pub description: String,
    /// `owner/name` on GitHub: its author's, or the list's own for a plugin kept in it.
    pub repo: String,
    /// None: the store's cards show no picture (the shared store no longer reads one from the list).
    pub picture: Option<String>,
    pub downloads: u64,
    /// Its downloads as a number set apart by thousands: "1,234".
    pub downloads_count: String,
    /// Its downloads in words: "1,234 downloads".
    pub downloads_text: String,
    /// When it was last updated, if known: "Updated 3 days ago".
    pub updated_text: Option<String>,
    pub tags: Vec<String>,
    /// The version installed, if it is.
    pub installed: Option<String>,
    /// A newer release than the version installed is known.
    pub update: bool,
    /// "Installed" or "Update", if either.
    pub badge: Option<String>,
}

/// What Browse shows.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RegistryList {
    pub cards: Vec<RegistryCard>,
    /// "Showing 12 plugins".
    pub summary: String,
    /// A line above the list: why the list couldn't be read, and how old the one shown is.
    pub note: Option<String>,
    /// What the list says while it has no card: nothing found, or nothing to show yet.
    pub empty: String,
    /// The updates known for the plugins installed.
    pub updates: u32,
    /// Those of them whose plugin the list doesn't show (from Install from URL), by name.
    pub unlisted_updates: Vec<PluginUpdate>,
    /// The search, the order and whether only what is installed shows, as now.
    pub query: String,
    pub sort: RegistrySort,
    pub installed_only: bool,
}

/// An update known for a plugin installed.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PluginUpdate {
    pub id: String,
    pub name: String,
    /// "1.0.0 to 1.1.0".
    pub versions: String,
}

/// A block of a README, as a plugin's page draws it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ReadmeBlock {
    /// A heading, 1 (the largest) to 6.
    Heading {
        level: u8,
        text: String,
    },
    Paragraph {
        text: String,
    },
    /// A list item: how deep, and its number in a numbered list.
    Item {
        depth: u8,
        number: Option<u32>,
        text: String,
    },
    Quote {
        text: String,
    },
    /// Code, its lines as written, in a fixed-width face.
    Code {
        text: String,
    },
    /// A line across.
    Rule,
    /// A picture: its caption (maybe empty), and what [`PluginRegistry::load_picture`] takes.
    Picture {
        caption: String,
        address: String,
    },
}

/// A picture of a plugin's page or card, read and checked: a PNG, JPEG or WebP as it came, at most
/// 2 MB and 4096 pixels a side, and its size in pixels.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RegistryPicture {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl From<shared::pictures::Picture> for RegistryPicture {
    fn from(p: shared::pictures::Picture) -> RegistryPicture {
        RegistryPicture { bytes: p.bytes, width: p.width, height: p.height }
    }
}

/// A plugin's page.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct RegistryPage {
    pub card: RegistryCard,
    /// Its newest version and the one installed: "Version 1.2.0 (installed: 1.0.0)".
    pub version_line: Option<String>,
    /// Where it lives: "github.com/owner/name", and its address, for the system's browser.
    pub repo_line: String,
    pub repo_url: String,
    /// When it was last updated: "Last update: 3 days ago", and its releases' page on GitHub, which
    /// the line opens in the system's browser.
    pub updated_line: Option<String>,
    pub updated_url: Option<String>,
    /// While it's installed, as its manifest says: its author's page (the By line opens it) and
    /// where to support its author.
    pub author_url: Option<String>,
    pub funding_url: Option<String>,
    /// While it's installed: whether it's on. None: not installed.
    pub on: Option<bool>,
    /// What it can do, as the import screen says, while it's installed.
    pub can_do: Option<String>,
    /// While Restricted mode keeps it from being turned on: why.
    pub restricted_note: Option<String>,
    pub readme: Vec<ReadmeBlock>,
    /// What the page says where its README would be, when it has none.
    pub no_readme: Option<String>,
    /// Its newest release's notes.
    pub notes: Vec<ReadmeBlock>,
    /// Why its page couldn't be read again.
    pub note: Option<String>,
}

/// A download, offered on the import screen; `refused` (in `offer`) if it can't come in.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct RegistryOffer {
    pub offer: PluginOffer,
    /// Its id, once read.
    pub id: String,
}

/// A download waiting on the import screen.
struct Pending {
    download: Download,
    id: String,
}

/// The plugin store over the plugins `plugins`, kept in a folder of its own.
#[derive(uniffi::Object)]
pub struct PluginRegistry {
    plugins: Arc<Plugins>,
    store: Store,
    network: Arc<dyn RegistryNetwork>,
    /// The list as last read or kept, read once from the disk.
    catalogue: Mutex<Option<Catalogue>>,
    /// What Browse shows of it: the search, the order (kept between runs) and whether only what is
    /// installed.
    browse: Mutex<Browse>,
    /// Why the list couldn't be read, the last time it was asked.
    problem: Mutex<Option<Problem>>,
    pending: Mutex<Option<Pending>>,
}

impl std::fmt::Debug for PluginRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginRegistry").field("store", &self.store).finish_non_exhaustive()
    }
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What went wrong, in the app's words.
pub(crate) fn problem_words(problem: &Problem) -> String {
    match problem {
        Problem::Unreachable(_) => "Couldn't connect. Check your internet connection.".to_owned(),
        Problem::NotFound => "Nothing was found at that address.".to_owned(),
        Problem::RateLimited => "GitHub has had too many requests from here. Try again in an hour.".to_owned(),
        Problem::Status(status) => format!("The server answered {status}."),
        Problem::Unreadable => "What came back can't be read.".to_owned(),
        Problem::TooBig => "This plugin is too big to download.".to_owned(),
        Problem::NotHttps => "Only https addresses can be used.".to_owned(),
        Problem::Redirected => "The download was sent somewhere it may not go.".to_owned(),
        Problem::NotAnAddress => "That isn't a web address or a GitHub repository.".to_owned(),
        Problem::NoPluginFile => "This release has no plugin file.".to_owned(),
        Problem::Size => "The downloaded file isn't the size its release says.".to_owned(),
        Problem::Digest => "The downloaded file doesn't match its release.".to_owned(),
        Problem::OtherPlugin => "This file is a different plugin than the list says.".to_owned(),
    }
}

/// A day as `YYYY-MM-DD`, from seconds since 1970.
pub(crate) fn day_of(seconds: u64) -> String {
    // days since 1970 to a civil date (proleptic Gregorian)
    let days = i64::try_from(seconds / 86_400).unwrap_or(0) + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `n` with its thousands set apart: "1,234".
pub(crate) fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    grouped
}

/// `n` downloads in words, its thousands set apart.
pub(crate) fn downloads_text(n: u64) -> String {
    if n == 1 {
        return "1 download".to_owned();
    }
    format!("{} downloads", grouped(n))
}

/// How long ago, in words: "3 days ago".
pub(crate) fn ago_words(ago: Ago) -> String {
    match ago {
        Ago::Moments => "a few seconds ago".to_owned(),
        Ago::Minutes(1) => "a minute ago".to_owned(),
        Ago::Minutes(n) => format!("{n} minutes ago"),
        Ago::Hours(1) => "an hour ago".to_owned(),
        Ago::Hours(n) => format!("{n} hours ago"),
        Ago::Days(1) => "a day ago".to_owned(),
        Ago::Days(n) => format!("{n} days ago"),
        Ago::Months(1) => "a month ago".to_owned(),
        Ago::Months(n) => format!("{n} months ago"),
        Ago::Years(1) => "a year ago".to_owned(),
        Ago::Years(n) => format!("{n} years ago"),
    }
}

/// How long ago `time` (as GitHub writes it) was, now, in words.
fn ago_of(time: &str) -> Option<String> {
    shared::seconds_of(time).map(|then| ago_words(shared::ago(then, shared::now())))
}

fn card(listing: &Listing) -> RegistryCard {
    let badge = if listing.update {
        Some("Update".to_owned())
    } else {
        listing.installed.as_ref().map(|_| "Installed".to_owned())
    };
    let e = &listing.entry;
    RegistryCard {
        id: e.id.clone(),
        name: e.name.clone(),
        author: e.author.clone(),
        author_line: format!("By {}", e.author),
        description: e.description.clone(),
        repo: e.repo.clone(),
        picture: None,
        downloads: listing.downloads,
        downloads_count: grouped(listing.downloads),
        downloads_text: downloads_text(listing.downloads),
        updated_text: listing.updated.as_deref().and_then(ago_of).map(|ago| format!("Updated {ago}")),
        tags: e.tags.clone(),
        installed: listing.installed.clone(),
        update: listing.update,
        badge,
    }
}

/// A release's notes (Markdown) as a page's blocks, without pictures.
pub(crate) fn notes_blocks(markdown: &str) -> Vec<ReadmeBlock> {
    page_blocks(readme::blocks(markdown).into_iter().filter(|b| b.kind != readme::Kind::Picture))
}

/// The README of the plugin at `home` as its page's blocks, with its pictures.
pub(crate) fn readme_blocks(markdown: &str, home: &Home) -> Vec<ReadmeBlock> {
    page_blocks(readme::page(markdown, home).into_iter())
}

fn page_blocks(blocks: impl Iterator<Item = readme::Block>) -> Vec<ReadmeBlock> {
    blocks
        .map(|b| match b.kind {
            readme::Kind::Heading(level) => ReadmeBlock::Heading { level, text: b.text },
            readme::Kind::Paragraph => ReadmeBlock::Paragraph { text: b.text },
            readme::Kind::Item { depth, number } => ReadmeBlock::Item { depth, number, text: b.text },
            readme::Kind::Quote => ReadmeBlock::Quote { text: b.text },
            readme::Kind::Code => ReadmeBlock::Code { text: b.text },
            readme::Kind::Rule => ReadmeBlock::Rule,
            readme::Kind::Picture => ReadmeBlock::Picture { caption: b.text, address: b.picture },
        })
        .collect()
}

fn refused(words: String) -> RegistryOffer {
    RegistryOffer {
        offer: PluginOffer { name: String::new(), message: String::new(), refused: Some(words) },
        id: String::new(),
    }
}

impl PluginRegistry {
    /// The app's network as the shared store asks it.
    fn fetch(&self, request: Request) -> Response {
        let headers = request.headers.into_iter().map(|(name, value)| PluginHeader { name, value }).collect();
        let answer =
            self.network.fetch(PluginRequest { method: request.method, url: request.url, headers, body: request.body });
        Response {
            status: answer.status,
            headers: answer.headers.into_iter().map(|h| (h.name, h.value)).collect(),
            body: answer.body,
            error: answer.error,
        }
    }

    /// The plugins installed, as the store knows them.
    fn installed(&self) -> Vec<Installed> {
        self.plugins
            .plugins()
            .into_iter()
            .map(|p| Installed { apps_own: self.plugins.is_shipped(&p.id), id: p.id, version: p.version })
            .collect()
    }

    /// The list as kept, read from the disk the first time.
    fn catalogue(&self) -> Option<Catalogue> {
        let mut kept = locked(&self.catalogue);
        if kept.is_none() {
            *kept = self.store.kept();
        }
        kept.clone()
    }

    /// Browse's list from `catalogue`, as it shows now.
    fn list_of(&self, catalogue: Option<&Catalogue>) -> RegistryList {
        let installed = self.installed();
        let browse = locked(&self.browse).clone();
        let cards: Vec<RegistryCard> =
            catalogue.map(|c| self.listings(c, &installed, &browse).iter().map(card).collect()).unwrap_or_default();
        let known = self.known_updates(catalogue, &installed);
        let updates = u32::try_from(known.len()).unwrap_or(u32::MAX);
        let unlisted_updates = self.unlisted(catalogue, &installed, known);
        let note = locked(&self.problem).as_ref().map(|_| match catalogue {
            Some(c) if c.read_at > 0 => {
                format!("Couldn't reach the plugin list. This is the list from {}.", day_of(c.read_at))
            }
            Some(_) => "Couldn't reach the plugin list. This is the list kept from before.".to_owned(),
            None => "Couldn't reach the plugin list.".to_owned(),
        });
        let empty = if catalogue.is_none() {
            "The plugin list isn't here yet.".to_owned()
        } else if browse.installed_only && browse.query.trim().is_empty() {
            "Nothing from the plugin list is installed.".to_owned()
        } else if browse.query.trim().is_empty() {
            "No plugins for this app yet.".to_owned()
        } else {
            "No plugins found.".to_owned()
        };
        let summary = if cards.len() == 1 {
            "Showing 1 plugin".to_owned()
        } else {
            format!("Showing {} plugins", grouped(cards.len() as u64))
        };
        RegistryList {
            cards,
            summary,
            note,
            empty,
            updates,
            unlisted_updates,
            query: browse.query,
            sort: browse.sort.into(),
            installed_only: browse.installed_only,
        }
    }

    /// Where each of `installed` gets its updates from, by id: where it came from, else its entry in
    /// the list. One installed from a file's address has no repository noted, and the list's entry
    /// of its id may be someone else's plugin: that is its home only if the file was a release's of
    /// the entry's repository.
    fn homes(&self, catalogue: Option<&Catalogue>, installed: &[Installed]) -> BTreeMap<String, Home> {
        let mut homes = self.store.update_homes(catalogue, installed);
        homes.retain(|id, home| match self.store.origin(id) {
            Some(origin) if origin.repo.is_none() => {
                let releases = format!("{}/{}/releases/download/", self.store.sources().web, home.repo);
                origin.url.get(..releases.len()).is_some_and(|start| start.eq_ignore_ascii_case(&releases))
            }
            _ => true,
        });
        homes
    }

    /// The updates known from what is kept, each from its plugin's own home.
    fn known_updates(&self, catalogue: Option<&Catalogue>, installed: &[Installed]) -> Vec<Update> {
        let mut updates = self.store.kept_updates(catalogue, installed);
        if !updates.is_empty() {
            let homes = self.homes(catalogue, installed);
            updates.retain(|u| homes.contains_key(&u.id));
        }
        updates
    }

    /// What Browse lists, an update shown only where the plugin's own home has one: the entry of its
    /// id may be another repository's.
    fn listings(&self, catalogue: &Catalogue, installed: &[Installed], browse: &Browse) -> Vec<Listing> {
        let known = self.known_updates(Some(catalogue), installed);
        let mut all = self.store.listings(catalogue, installed, browse);
        for listing in &mut all {
            listing.update = known.iter().any(|u| u.id == listing.entry.id);
        }
        all
    }

    /// Those of `updates` whose plugin the list doesn't show, by name.
    fn unlisted(
        &self,
        catalogue: Option<&Catalogue>,
        installed: &[Installed],
        updates: Vec<Update>,
    ) -> Vec<PluginUpdate> {
        if updates.is_empty() {
            return Vec::new();
        }
        let listed = catalogue.map(|c| self.store.listings(c, installed, &Browse::default())).unwrap_or_default();
        let here = self.plugins.plugins();
        let mut unlisted: Vec<PluginUpdate> = updates
            .into_iter()
            .filter(|u| listed.iter().all(|l| l.entry.id != u.id))
            .map(|u| PluginUpdate {
                name: here.iter().find(|p| p.id == u.id).map_or_else(|| u.id.clone(), |p| p.name.clone()),
                versions: format!("{} to {}", u.installed, u.latest),
                id: u.id,
            })
            .collect();
        unlisted.sort_by_key(|u| u.name.to_lowercase());
        unlisted
    }

    /// The newest release of `entry` downloaded, and the words saying where from.
    fn download_listed(&self, entry: &Entry) -> (Result<Download, Problem>, String) {
        let source = match &entry.folder {
            Some(folder) => Source::Folder { id: entry.id.clone(), folder: folder.clone() },
            None => Source::Repo(entry.repo.clone()),
        };
        let fetch = |r: Request| self.fetch(r);
        let download = self.store.download(&source, Some(&entry.id), true, shared::now(), &fetch);
        (download, format!("From github.com/{}.", entry.repo))
    }

    /// Installed plugin `id`'s newest release downloaded from its home ([`PluginRegistry::homes`]),
    /// never from another repository's entry of the same id. None if it has no home.
    fn download_update(&self, id: &str) -> Option<(Result<Download, Problem>, String)> {
        let catalogue = self.catalogue();
        let home = self.homes(catalogue.as_ref(), &self.installed()).remove(id)?;
        let same = |e: &&Entry| {
            let listed = e.home();
            listed.repo.eq_ignore_ascii_case(&home.repo) && listed.folder == home.folder
        };
        if let Some(entry) = catalogue.as_ref().and_then(|c| c.registry.entry(id)).filter(same) {
            return Some(self.download_listed(entry));
        }
        let from = format!("From github.com/{} (not on the plugin list).", home.repo);
        let source = match home.folder {
            Some(folder) => Source::Folder { id: id.to_owned(), folder },
            None => Source::Repo(home.repo),
        };
        let fetch = |r: Request| self.fetch(r);
        Some((self.store.download(&source, Some(id), false, shared::now(), &fetch), from))
    }

    /// The listing of plugin `id`, as Browse shows it now.
    fn listing(&self, id: &str) -> Option<Listing> {
        let catalogue = self.catalogue()?;
        let installed = self.installed();
        let mut all = self.listings(&catalogue, &installed, &Browse { sort: Sort::Name, ..Browse::default() });
        let at = all.iter().position(|l| l.entry.id == id)?;
        Some(all.swap_remove(at))
    }

    /// The newest release of `entry` as last read: its repository's, or for a plugin in a folder of
    /// the list's, what the downloads file says.
    fn kept_release(&self, entry: &Entry) -> Option<Release> {
        match entry.folder {
            Some(_) => self.catalogue()?.folder_release(entry),
            None => self.store.kept_release(&entry.repo),
        }
    }

    /// Plugin `id`'s page from `release` and `readme` (none: it has none, or it was never read),
    /// and why they couldn't be read again.
    fn page_of(
        &self,
        listing: &Listing,
        release: Option<Release>,
        readme: Option<String>,
        asked: bool,
        note: Option<String>,
    ) -> RegistryPage {
        let (id, home) = (&listing.entry.id, listing.entry.home());
        let info = self.plugins.plugins().into_iter().find(|p| &p.id == id);
        let newest = release.as_ref().map(|r| r.version.clone()).or_else(|| listing.latest.clone());
        let version_line = match (&newest, &info) {
            (Some(newest), Some(p)) if *newest != p.version => {
                Some(format!("Version {} (installed: {})", newest, p.version))
            }
            (Some(newest), _) => Some(format!("Version {newest}")),
            (None, Some(p)) => Some(format!("Installed: {}", p.version)),
            (None, None) => None,
        };
        let updated = release.as_ref().and_then(|r| r.published.clone()).or_else(|| listing.updated.clone());
        let restricted_note = info
            .as_ref()
            .filter(|p| !p.on && self.plugins.restricted() && !p.bundled)
            .map(|_| "Restricted mode is on, so plugins from outside the app don't run. Turn it off on the Plugins page to use this one.".to_owned());
        let readme_blocks_read = readme.as_deref().map(|r| readme_blocks(r, &home)).unwrap_or_default();
        // (said once its README was asked for: not before, from what is kept)
        let no_readme =
            (asked && readme_blocks_read.is_empty() && note.is_none()).then(|| "This plugin has no README.".to_owned());
        let updated_line = updated.as_deref().and_then(ago_of).map(|ago| format!("Last update: {ago}"));
        // a folder's releases are the list repository's, many plugins' among them
        let updated_url = updated_line.as_ref().map(|_| match &listing.entry.folder {
            Some(_) => format!("https://github.com/{}/releases", listing.entry.repo),
            None => format!("https://github.com/{}/releases/latest", listing.entry.repo),
        });
        let (author_url, funding_url) = info.as_ref().map(|p| self.plugins.links_of(&p.id)).unwrap_or_default();
        RegistryPage {
            card: card(listing),
            version_line,
            repo_line: format!("github.com/{}", listing.entry.repo),
            repo_url: home.web(),
            updated_line,
            updated_url,
            author_url,
            funding_url,
            on: info.as_ref().map(|p| p.on),
            can_do: info.as_ref().and_then(|p| self.plugins.can_do_of(&p.id)),
            restricted_note,
            readme: readme_blocks_read,
            no_readme,
            notes: release.as_ref().map(|r| notes_blocks(&r.notes)).unwrap_or_default(),
            note,
        }
    }

    /// A download read as an import is, checked against the id it must have, and offered: the
    /// import screen's words with where it came from, or why it can't come in.
    fn offer_download(&self, download: Result<Download, Problem>, from: String) -> RegistryOffer {
        let download = match download {
            Ok(download) => download,
            Err(problem) => {
                log::warn!("a plugin wasn't downloaded from the store: {problem:?}");
                return refused(problem_words(&problem));
            }
        };
        let id = match package::read_package(&download.bytes) {
            Ok(package) => package.manifest.id,
            // the import screen's own words for what it is
            Err(_) => return RegistryOffer { offer: self.plugins.inspect(download.bytes), id: String::new() },
        };
        if let Err(problem) = download.check_id(&id) {
            log::warn!("a download from the store was another plugin: {id}");
            return refused(problem_words(&problem));
        }
        let mut offer = self.plugins.inspect(download.bytes.clone());
        if offer.refused.is_none() {
            offer.message.push('\n');
            offer.message.push_str(&from);
            *locked(&self.pending) = Some(Pending { download, id: id.clone() });
        }
        RegistryOffer { offer, id }
    }
}

#[uniffi::export]
impl PluginRegistry {
    /// The store over `plugins`, kept in the folder `folder` (made as needed), reaching the network
    /// through `network`.
    #[uniffi::constructor]
    pub fn new(plugins: Arc<Plugins>, folder: String, network: Arc<dyn RegistryNetwork>) -> Arc<PluginRegistry> {
        Arc::new(PluginRegistry::with_store(plugins, Store::new(folder, package::app(), sources()), network))
    }

    /// What Browse shows from what is kept (quick), as its search, order and filter are now.
    pub fn list(&self) -> RegistryList {
        let catalogue = self.catalogue();
        self.list_of(catalogue.as_ref())
    }

    /// Browse searched for `query` (quick): each word of it in a plugin's name, author, description,
    /// id or tags.
    pub fn search(&self, query: String) -> RegistryList {
        locked(&self.browse).query = query;
        self.list()
    }

    /// Browse in the order `sort` (quick), kept for the next run.
    pub fn sort_by(&self, sort: RegistrySort) -> RegistryList {
        locked(&self.browse).sort = sort.into();
        self.store.set_sort(sort.into());
        self.list()
    }

    /// Browse showing only the plugins installed, or all (quick).
    pub fn show_installed_only(&self, only: bool) -> RegistryList {
        locked(&self.browse).installed_only = only;
        self.list()
    }

    /// The list read again (if `force`, or the copy kept is over an hour old) and the installed
    /// plugins' releases read for updates (each at most every 6 hours, or every time if `force`),
    /// then what Browse shows. Reads the network: not on the interface's thread.
    pub fn refresh(&self, force: bool) -> RegistryList {
        let now = shared::now();
        let fetch = |r: Request| self.fetch(r);
        let refreshed = self.store.refresh(now, force, &fetch);
        if let Some(problem) = &refreshed.problem {
            log::info!("the plugin list wasn't read: {problem:?}");
        }
        *locked(&self.problem) = refreshed.problem;
        if let Some(catalogue) = &refreshed.catalogue {
            *locked(&self.catalogue) = Some(catalogue.clone());
        }
        let catalogue = self.catalogue();
        let age = if force { 1 } else { shared::RELEASE_AGE };
        self.store.check_updates(catalogue.as_ref(), &self.installed(), now, age, &fetch);
        self.list_of(catalogue.as_ref())
    }

    /// Check for updates (the Plugins page's): the list and every installed plugin's release read
    /// again; the words to tell, "No updates found." or how many. Reads the network: not on the
    /// interface's thread.
    pub fn check_updates(&self) -> String {
        let list = self.refresh(true);
        match list.updates {
            _ if list.note.is_some() && list.updates == 0 => list.note.unwrap_or_default(),
            0 => "No updates found.".to_owned(),
            1 => "1 plugin has an update.".to_owned(),
            n => format!("{n} plugins have an update."),
        }
    }

    /// How many updates are known (quick): for the Plugins page's Browse row.
    pub fn updates_known(&self) -> u32 {
        let catalogue = self.catalogue();
        u32::try_from(self.known_updates(catalogue.as_ref(), &self.installed()).len()).unwrap_or(u32::MAX)
    }

    /// The updates known whose plugin the list doesn't show (quick), by name: for a row each on the
    /// Plugins page, as Browse has no page of theirs.
    pub fn unlisted_updates(&self) -> Vec<PluginUpdate> {
        let (catalogue, installed) = (self.catalogue(), self.installed());
        self.unlisted(catalogue.as_ref(), &installed, self.known_updates(catalogue.as_ref(), &installed))
    }

    /// Plugin `id`'s page from what is kept (quick); none if the list doesn't show it.
    pub fn page(&self, id: String) -> Option<RegistryPage> {
        let listing = self.listing(&id)?;
        let release = self.kept_release(&listing.entry);
        let readme = self.store.kept_readme(&listing.entry.home());
        Some(self.page_of(&listing, release, readme, false, None))
    }

    /// Plugin `id`'s page with its release and README read again (what is kept if they can't be).
    /// Reads the network: not on the interface's thread.
    pub fn load_page(&self, id: String) -> Option<RegistryPage> {
        let listing = self.listing(&id)?;
        let (now, fetch) = (shared::now(), |r: Request| self.fetch(r));
        let entry = &listing.entry;
        let release = if entry.folder.is_some() {
            // (unchanged, or not to be had: as it was)
            if let Some(stats) = self.store.stats_again(now, &fetch)
                && let Some(catalogue) = locked(&self.catalogue).as_mut()
            {
                catalogue.stats = stats;
            }
            self.kept_release(entry).ok_or(Problem::NotFound)
        } else {
            self.store.release(&entry.repo, now, 0, false, &fetch)
        };
        let readme = self.store.readme(&entry.home(), now, &fetch);
        let note = match (&release, &readme) {
            (Err(problem), _) | (_, Err(problem)) if !matches!(problem, Problem::NotFound) => {
                Some(problem_words(problem))
            }
            _ => None,
        };
        // (the listing again: its update known now)
        let listing = self.listing(&id).unwrap_or(listing);
        Some(self.page_of(&listing, release.ok(), readme.ok(), true, note))
    }

    /// The picture at `address` (a card's or a page's): as kept if it was read in the last day, else
    /// read again; none if it can't be had or isn't a picture the store shows. Reads the network:
    /// not on the interface's thread.
    pub fn load_picture(&self, address: String) -> Option<RegistryPicture> {
        match self.store.picture(&address, shared::now(), &|r: Request| self.fetch(r)) {
            Ok(picture) => Some(picture.into()),
            Err(problem) => {
                log::info!("the plugin store's picture {address} wasn't read: {problem:?}");
                None
            }
        }
    }

    /// Listed plugin `id`'s newest release downloaded, checked and offered on the import screen;
    /// nothing kept until [`PluginRegistry::install`]. Reads the network: not on the interface's
    /// thread.
    pub fn offer(&self, id: String) -> RegistryOffer {
        let Some(entry) = self.catalogue().and_then(|c| c.registry.entry(&id).cloned()) else {
            return refused("This plugin isn't on the plugin list.".to_owned());
        };
        let (download, from) = self.download_listed(&entry);
        self.offer_download(download, from)
    }

    /// Installed plugin `id`'s newest release downloaded, checked and offered on the import screen:
    /// from where it came from, else its entry in the list. Reads the network: not on the
    /// interface's thread.
    pub fn offer_update(&self, id: String) -> RegistryOffer {
        match self.download_update(&id) {
            Some((download, from)) => self.offer_download(download, from),
            None => refused("There's nowhere to look for updates of this plugin.".to_owned()),
        }
    }

    /// What Install from URL was given (`owner/name`, a GitHub address or a file's address)
    /// downloaded, checked and offered on the import screen. Reads the network: not on the
    /// interface's thread.
    pub fn offer_url(&self, text: String) -> RegistryOffer {
        // the list's own repository: a plugin in a folder of it, as listed
        let list_repo = &self.store.sources().repo;
        if let Some(folder) = shared::folder_of(&text, list_repo) {
            let entry = self.catalogue().and_then(|c| c.registry.entry_of_folder(&folder).map(|e| e.id.clone()));
            return self.offer(entry.unwrap_or_default());
        }
        let source = match shared::source_of(&text) {
            Ok(source) => source,
            Err(problem) => return refused(problem_words(&problem)),
        };
        let fetch = |r: Request| self.fetch(r);
        let catalogue = self.catalogue();
        let (download, from) = match &source {
            // the list's repository itself is no one plugin
            Source::Repo(repo) if repo.eq_ignore_ascii_case(list_repo) => return self.offer(String::new()),
            // (what was typed is never read as one)
            Source::Folder { id, .. } => return self.offer(id.clone()),
            Source::Repo(repo) => {
                let entry = catalogue.as_ref().and_then(|c| c.registry.entry_of_repo(repo));
                let from = if entry.is_some() {
                    format!("From github.com/{repo}.")
                } else {
                    format!("From github.com/{repo} (not on the plugin list).")
                };
                let expect = entry.map(|e| e.id.clone());
                (self.store.download(&source, expect.as_deref(), entry.is_some(), shared::now(), &fetch), from)
            }
            Source::File(url) => {
                let host = craft_plugin_host::network::host_of(url).unwrap_or_default();
                let from = format!("From {host} (not on the plugin list).");
                (self.store.download(&source, None, false, shared::now(), &fetch), from)
            }
        };
        self.offer_download(download, from)
    }

    /// Installs the download offered, as an import (off, unless it is an update of one that is
    /// on), and notes where it came from for its updates; what to say if it couldn't be.
    pub fn install(&self) -> Option<String> {
        let Some(Pending { download, id }) = locked(&self.pending).take() else {
            return Some("Nothing is waiting to be installed.".to_owned());
        };
        let said = self.plugins.install(download.bytes);
        if said.is_none() {
            self.store.installed(&id, download.origin);
        }
        said
    }

    /// The download offered let go.
    pub fn decline(&self) {
        *locked(&self.pending) = None;
    }

    /// Plugin `id` removed on the Plugins page: where it came from forgotten.
    pub fn forget(&self, id: String) {
        self.store.forget(&id);
    }
}

impl PluginRegistry {
    /// The store `store` over `plugins`.
    pub(crate) fn with_store(plugins: Arc<Plugins>, store: Store, network: Arc<dyn RegistryNetwork>) -> PluginRegistry {
        let sort = store.sort();
        PluginRegistry {
            plugins,
            store,
            network,
            browse: Mutex::new(Browse { sort, ..Browse::default() }),
            catalogue: Mutex::new(None),
            problem: Mutex::new(None),
            pending: Mutex::new(None),
        }
    }
}
