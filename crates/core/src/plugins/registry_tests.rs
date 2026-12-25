//! The plugin store in the app: Browse from a list served by a fake network (as a local server would
//! serve it), a plugin's page, Install showing what it can do before anything is kept and keeping it
//! off, Update, Install from URL, offline, and Remove forgetting where it came from.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::host::tests::{START_AND_MESSAGE, module};
use super::registry::{PluginRegistry, ReadmeBlock, RegistryNetwork, RegistrySort, day_of, downloads_text};
use super::tests::package_of;
use super::{PluginHeader, PluginRequest, PluginResponse, Plugins, package, registry as store};

/// A network of fixed answers by address; one it doesn't know answers 404, and while it is down
/// nothing answers.
#[derive(Default)]
struct Net {
    answers: Mutex<HashMap<String, PluginResponse>>,
    down: AtomicBool,
    asked: Mutex<Vec<String>>,
}

impl Net {
    fn answer(&self, url: &str, status: u16, headers: &[(&str, &str)], body: &[u8]) {
        let headers =
            headers.iter().map(|(n, v)| PluginHeader { name: (*n).to_owned(), value: (*v).to_owned() }).collect();
        let answer = PluginResponse { status, headers, body: body.to_vec(), error: None };
        self.answers.lock().unwrap().insert(url.to_owned(), answer);
    }
}

impl RegistryNetwork for Net {
    fn fetch(&self, request: PluginRequest) -> PluginResponse {
        self.asked.lock().unwrap().push(request.url.clone());
        if self.down.load(Ordering::SeqCst) {
            return PluginResponse {
                status: 0,
                headers: Vec::new(),
                body: Vec::new(),
                error: Some("offline".to_owned()),
            };
        }
        self.answers.lock().unwrap().get(&request.url).cloned().unwrap_or(PluginResponse {
            status: 404,
            headers: Vec::new(),
            body: Vec::new(),
            error: None,
        })
    }
}

// ToonCraft's own list, not another app's
const LIST: &str = "https://raw.githubusercontent.com/bearcraft-studios/tooncraft-plugins/main/plugins.json";
const STATS: &str = "https://raw.githubusercontent.com/bearcraft-studios/tooncraft-plugins/main/stats.json";
const RELEASE: &str = "https://api.github.com/repos/jane/hello/releases/latest";
const README: &str = "https://raw.githubusercontent.com/jane/hello/HEAD/README.md";
const HELLO: &str = "jane.hello";

fn dir(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("tooncraft-registry-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.to_string_lossy().into_owned()
}

/// A plugin file of `id` at `version`, doing nothing.
fn plugin_file(id: &str, version: &str) -> Vec<u8> {
    plugin_file_with(id, version, json!({}))
}

/// [plugin_file]'s, its manifest given the fields of `more` as well.
fn plugin_file_with(id: &str, version: &str, more: serde_json::Value) -> Vec<u8> {
    let mut manifest = json!({
        "id": id, "name": "Hello", "version": version, "minAppVersion": "0.0.1", "api": 1,
        "author": "Jane Doe", "description": "Says hello.", "apps": { "tooncraft": "0.0.1" }
    });
    for (key, value) in more.as_object().into_iter().flatten() {
        manifest[key] = value.clone();
    }
    package_of(&manifest, &module(START_AND_MESSAGE), &[])
}

/// The list with `jane.hello`, its downloads, its README, and its release `version` carrying `file`
/// (its size and SHA-256 as they are).
fn serve(net: &Net, version: &str, file: &[u8]) {
    let list = json!({ "schema": 1, "plugins": [{
        "id": HELLO, "name": "Hello", "author": "Jane Doe", "description": "Says hello.",
        "repo": "jane/hello", "apps": ["procraft", "tooncraft"], "tags": ["example"]
    }]});
    net.answer(LIST, 200, &[], list.to_string().as_bytes());
    net.answer(
        STATS,
        200,
        &[],
        br#"{"plugins": {"jane.hello": {"downloads": 1234, "updated": "2026-12-01T10:00:00Z"}}}"#,
    );
    net.answer(README, 200, &[], b"# Hello\n\nSays **hello**.\n\n- one\n- two");
    let asset = format!("https://github.com/jane/hello/releases/download/v{version}/hello.craft-plugin");
    let release = json!({
        "tag_name": format!("v{version}"), "published_at": "2026-12-01T10:00:00Z", "body": "Better hello.",
        "assets": [{ "name": "hello.craft-plugin", "browser_download_url": asset, "size": file.len(),
            "digest": format!("sha256:{}", craft_plugin_host::digest::sha256(file)) }]
    });
    // (a new release has a new ETag)
    net.answer(RELEASE, 200, &[("ETag", &format!("\"{version}\""))], release.to_string().as_bytes());
    net.answer(&asset, 302, &[("Location", "https://release-assets.githubusercontent.com/hello")], b"");
    net.answer("https://release-assets.githubusercontent.com/hello", 200, &[], file);
}

fn registry(name: &str) -> (Arc<PluginRegistry>, Arc<Plugins>, Arc<Net>, String) {
    let folder = dir(name);
    let plugins = Plugins::kept_in(Some(format!("{folder}/plugins").into()), &[]);
    let net = Arc::new(Net::default());
    let registry = PluginRegistry::new(plugins.clone(), format!("{folder}/plugin-store"), net.clone());
    (registry, plugins, net, folder)
}

#[test]
fn the_store_reads_tooncraft_s_own_list_and_its_downloads() {
    assert_eq!(store::REGISTRY_REPO, "bearcraft-studios/tooncraft-plugins");
    let sources = store::sources();
    assert_eq!((sources.list.as_str(), sources.stats.as_str()), (LIST, STATS));
    let (registry, _plugins, net, folder) = registry("own-list");
    serve(&net, "1.0.0", &plugin_file(HELLO, "1.0.0"));
    let list = registry.refresh(true);
    assert_eq!((list.note, list.cards.len()), (None, 1));
    // the list and its downloads, from ToonCraft's repository and nowhere else
    let asked = net.asked.lock().unwrap().clone();
    let lists: Vec<&str> = asked.iter().map(String::as_str).filter(|u| u.ends_with(".json")).collect();
    assert_eq!(lists, [LIST, STATS]);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn browse_lists_the_plugins_for_this_app_with_their_downloads_found_and_sorted() {
    let (registry, _plugins, net, folder) = registry("browse");
    // nothing read yet: nothing to show, and why
    let empty = registry.list();
    assert!(empty.cards.is_empty());
    assert_eq!(empty.empty, "The plugin list isn't here yet.");
    serve(&net, "1.0.0", &plugin_file(HELLO, "1.0.0"));
    let list = registry.refresh(false);
    assert_eq!(list.note, None);
    let card = &list.cards[0];
    assert_eq!(
        (card.id.as_str(), card.downloads_text.as_str(), card.badge.as_deref()),
        (HELLO, "1,234 downloads", None)
    );
    assert_eq!((card.author_line.as_str(), card.downloads_count.as_str()), ("By Jane Doe", "1,234"));
    assert!(card.updated_text.as_deref().is_some_and(|u| u.starts_with("Updated ") && u.ends_with(" ago")), "{card:?}");
    assert_eq!(card.tags, ["example"]);
    assert_eq!(list.summary, "Showing 1 plugin");
    // the order kept for the next run, and only what is installed
    assert_eq!(registry.sort_by(RegistrySort::Name).sort, RegistrySort::Name);
    let only = registry.show_installed_only(true);
    assert!(only.cards.is_empty() && only.installed_only);
    assert_eq!(only.empty, "Nothing from the plugin list is installed.");
    registry.show_installed_only(false);
    // searched, from what is kept, at once
    assert_eq!(registry.search("HELLO jane".to_owned()).cards.len(), 1);
    let none = registry.search("nothing like it".to_owned());
    assert!(none.cards.is_empty());
    assert_eq!(none.empty, "No plugins found.");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn install_shows_what_it_can_do_first_keeps_nothing_until_accepted_and_keeps_it_off() {
    let (registry, plugins, net, folder) = registry("install");
    let file = plugin_file(HELLO, "1.0.0");
    serve(&net, "1.0.0", &file);
    registry.refresh(true);
    plugins.set_restricted(true);
    let offered = registry.offer(HELLO.to_owned());
    assert_eq!(offered.offer.refused, None);
    assert_eq!((offered.id.as_str(), offered.offer.name.as_str()), (HELLO, "Hello"));
    // what it can do, Restricted mode's note (on as the app is installed) and where it's from
    let words = &offered.offer.message;
    assert!(words.contains("anything ToonCraft can do"), "{words}");
    assert!(words.contains("Restricted mode is on"), "{words}");
    assert!(words.ends_with("From github.com/jane/hello."), "{words}");
    // nothing kept until it is accepted; let go, nothing waits
    assert!(plugins.plugins().iter().all(|p| p.id != HELLO));
    registry.decline();
    assert_eq!(registry.install().as_deref(), Some("Nothing is waiting to be installed."));
    registry.offer(HELLO.to_owned());
    assert_eq!(registry.install(), None);
    let hello = plugins.plugins().into_iter().find(|p| p.id == HELLO).unwrap();
    assert!(!hello.on, "installed off");
    // its page: installed, off, what it can do shown before it's turned on, and why it can't be
    let page = registry.load_page(HELLO.to_owned()).unwrap();
    assert_eq!(page.on, Some(false));
    assert!(page.can_do.as_deref().is_some_and(|w| w.contains("anything ToonCraft can do")));
    assert!(page.restricted_note.is_some());
    assert_eq!(page.card.badge.as_deref(), Some("Installed"));
    assert_eq!(page.version_line.as_deref(), Some("Version 1.0.0"));
    assert!(page.updated_line.as_deref().is_some_and(|u| u.starts_with("Last update: ")), "{:?}", page.updated_line);
    assert_eq!(
        (page.repo_line.as_str(), page.repo_url.as_str()),
        ("github.com/jane/hello", "https://github.com/jane/hello")
    );
    assert_eq!(page.card.author_line, "By Jane Doe");
    assert_eq!(page.readme.first(), Some(&ReadmeBlock::Heading { level: 1, text: "Hello".to_owned() }));
    assert_eq!(page.readme.get(1), Some(&ReadmeBlock::Paragraph { text: "Says hello.".to_owned() }));
    assert_eq!(page.notes, [ReadmeBlock::Paragraph { text: "Better hello.".to_owned() }]);
    // turned on once Restricted mode is off
    assert!(plugins.set_on(HELLO.to_owned(), true).is_some());
    plugins.set_restricted(false);
    assert_eq!(plugins.set_on(HELLO.to_owned(), true), None);
    let page = registry.page(HELLO.to_owned()).unwrap();
    assert_eq!((page.on, page.restricted_note), (Some(true), None));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_download_that_isn_t_the_listed_plugin_or_its_release_is_refused() {
    let (registry, plugins, net, folder) = registry("refused");
    serve(&net, "1.0.0", &plugin_file("mallory.hello", "1.0.0"));
    registry.refresh(true);
    let offered = registry.offer(HELLO.to_owned());
    assert_eq!(offered.offer.refused.as_deref(), Some("This file is a different plugin than the list says."));
    assert_eq!(registry.install().as_deref(), Some("Nothing is waiting to be installed."));
    // a file changed after its release was made
    let file = plugin_file(HELLO, "1.0.0");
    serve(&net, "1.0.0", &file);
    net.answer("https://release-assets.githubusercontent.com/hello", 200, &[], &plugin_file(HELLO, "1.0.1"));
    let offered = registry.offer(HELLO.to_owned());
    assert!(offered.offer.refused.is_some());
    // not a plugin at all: the import screen's own words
    net.answer("https://example.com/x.craft-plugin", 200, &[], b"not a zip");
    let offered = registry.offer_url("https://example.com/x.craft-plugin".to_owned());
    assert_eq!(offered.offer.refused.as_deref(), Some(package::refusal_text(package::Refusal::NotAPlugin).as_str()));
    // an address that isn't https, nothing asked of the network
    net.asked.lock().unwrap().clear();
    let offered = registry.offer_url("http://example.com/x.craft-plugin".to_owned());
    assert_eq!(offered.offer.refused.as_deref(), Some("Only https addresses can be used."));
    assert!(net.asked.lock().unwrap().is_empty());
    assert!(plugins.plugins().is_empty());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn an_update_is_known_shown_and_installed_keeping_the_plugin_on() {
    let (registry, plugins, net, folder) = registry("update");
    serve(&net, "1.0.0", &plugin_file(HELLO, "1.0.0"));
    registry.refresh(true);
    registry.offer(HELLO.to_owned());
    assert_eq!(registry.install(), None);
    plugins.set_restricted(false);
    assert_eq!(plugins.set_on(HELLO.to_owned(), true), None);
    assert_eq!(registry.updates_known(), 0);
    // a new release
    serve(&net, "1.1.0", &plugin_file(HELLO, "1.1.0"));
    let page = registry.load_page(HELLO.to_owned()).unwrap();
    assert!(page.card.update);
    assert_eq!(page.version_line.as_deref(), Some("Version 1.1.0 (installed: 1.0.0)"));
    assert_eq!(page.card.badge.as_deref(), Some("Update"));
    assert_eq!(registry.updates_known(), 1);
    let list = registry.list();
    assert_eq!((list.updates, list.cards[0].badge.as_deref()), (1, Some("Update")));
    // installed by a tap, after the import screen again
    let offered = registry.offer_update(HELLO.to_owned());
    assert!(offered.offer.message.ends_with("From github.com/jane/hello."), "{}", offered.offer.message);
    assert!(offered.offer.message.contains("Version 1.1.0"), "{}", offered.offer.message);
    assert_eq!(registry.install(), None);
    let hello = plugins.plugins().into_iter().find(|p| p.id == HELLO).unwrap();
    assert_eq!((hello.version.as_str(), hello.on), ("1.1.0", true));
    assert_eq!(registry.updates_known(), 0);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_page_links_its_releases_and_once_installed_its_author_and_where_to_support_them() {
    let (registry, _plugins, net, folder) = registry("links");
    let links = json!({ "authorUrl": "https://example.com/jane", "fundingUrl": "https://example.com/support" });
    serve(&net, "1.0.0", &plugin_file_with(HELLO, "1.0.0", links));
    registry.refresh(true);
    let page = registry.load_page(HELLO.to_owned()).unwrap();
    assert!(page.updated_line.is_some());
    assert_eq!(page.updated_url.as_deref(), Some("https://github.com/jane/hello/releases/latest"));
    // its manifest isn't read until it's downloaded
    assert_eq!((page.author_url, page.funding_url), (None, None));
    // the address copied from the page is one Install from URL takes
    assert_eq!(page.repo_url, "https://github.com/jane/hello");
    registry.offer(HELLO.to_owned());
    assert_eq!(registry.install(), None);
    let page = registry.load_page(HELLO.to_owned()).unwrap();
    assert_eq!(page.author_url.as_deref(), Some("https://example.com/jane"));
    assert_eq!(page.funding_url.as_deref(), Some("https://example.com/support"));
    // a manifest without them: none
    let (registry, _plugins, net, folder2) = self::registry("links-none");
    serve(&net, "1.0.0", &plugin_file(HELLO, "1.0.0"));
    registry.refresh(true);
    registry.offer(HELLO.to_owned());
    assert_eq!(registry.install(), None);
    let page = registry.load_page(HELLO.to_owned()).unwrap();
    assert_eq!((page.author_url, page.funding_url), (None, None));
    let _ = std::fs::remove_dir_all(folder);
    let _ = std::fs::remove_dir_all(folder2);
}

#[test]
fn offline_browse_shows_the_list_kept_and_says_how_old_it_is() {
    let (registry, _plugins, net, folder) = registry("offline");
    serve(&net, "1.0.0", &plugin_file(HELLO, "1.0.0"));
    registry.refresh(true);
    assert!(registry.load_page(HELLO.to_owned()).is_some_and(|p| p.note.is_none()));
    net.down.store(true, Ordering::SeqCst);
    // a store opened again later (a new start), offline
    let plugins = Plugins::kept_in(Some(format!("{folder}/plugins").into()), &[]);
    let again = PluginRegistry::new(plugins, format!("{folder}/plugin-store"), net.clone());
    let list = again.refresh(true);
    assert_eq!(list.cards.len(), 1);
    let today = day_of(craft_plugin_host::registry::now());
    assert_eq!(list.note, Some(format!("Couldn't reach the plugin list. This is the list from {today}.")));
    // its page from what was kept
    assert!(again.load_page(HELLO.to_owned()).is_some_and(|p| !p.readme.is_empty() && p.no_readme.is_none()));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn install_from_url_says_where_it_came_from_and_removing_it_forgets_that() {
    let (registry, plugins, net, folder) = registry("url");
    let file = plugin_file(HELLO, "1.0.0");
    serve(&net, "1.0.0", &file);
    // a repository, before the list was ever read: not on the plugin list as far as it knows
    let offered = registry.offer_url("https://github.com/jane/hello".to_owned());
    assert!(
        offered.offer.message.ends_with("From github.com/jane/hello (not on the plugin list)."),
        "{}",
        offered.offer.message
    );
    registry.decline();
    // a file's own address
    net.answer("https://example.com/hello.craft-plugin", 200, &[], &file);
    let offered = registry.offer_url("https://example.com/hello.craft-plugin".to_owned());
    assert!(offered.offer.message.ends_with("From example.com (not on the plugin list)."), "{}", offered.offer.message);
    assert_eq!(registry.install(), None);
    assert!(plugins.plugins().iter().any(|p| p.id == HELLO));
    // a file's address gives no updates; removed, it is forgotten
    let store =
        craft_plugin_host::registry::Store::new(format!("{folder}/plugin-store"), package::app(), store::sources());
    assert_eq!(store.origin(HELLO).map(|o| o.repo), Some(None));
    assert!(plugins.remove(HELLO.to_owned()));
    registry.forget(HELLO.to_owned());
    assert_eq!(store.origin(HELLO), None);
    // what isn't an address
    let offered = registry.offer_url("jane".to_owned());
    assert_eq!(offered.offer.refused.as_deref(), Some("That isn't a web address or a GitHub repository."));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn days_and_downloads_read_as_people_write_them() {
    assert_eq!(day_of(0), "1970-01-01");
    assert_eq!(day_of(951_782_400), "2000-02-29");
    assert_eq!(day_of(1_700_000_000), "2023-11-14");
    assert_eq!(day_of(1_798_675_200), "2026-12-31");
    assert_eq!(downloads_text(1), "1 download");
    assert_eq!(downloads_text(0), "0 downloads");
    assert_eq!(downloads_text(999), "999 downloads");
    assert_eq!(downloads_text(1_000), "1,000 downloads");
    assert_eq!(downloads_text(1_234_567), "1,234,567 downloads");
}

#[test]
fn a_core_plugin_removed_stays_removed_and_comes_back_off_when_restored() {
    let folder = dir("restore");
    let own: &'static [u8] = Box::leak(plugin_file("jane.own", "1.0.0").into_boxed_slice());
    let files: &'static [(&'static str, &'static [u8])] = Box::leak(Box::new([("own", own)]));
    let start = || {
        let plugins = Plugins::kept_in(Some(format!("{folder}/plugins").into()), files);
        plugins.use_core_files(files);
        plugins
    };
    let plugins = start();
    assert!(plugins.removed_core().is_empty());
    assert_eq!(plugins.set_on("jane.own".to_owned(), true), None);
    assert!(plugins.remove("jane.own".to_owned()));
    let removed = plugins.removed_core();
    assert_eq!(removed.len(), 1);
    assert_eq!(
        (removed[0].id.as_str(), removed[0].name.as_str(), removed[0].description.as_str()),
        ("jane.own", "Hello", "Says hello.")
    );
    // it stays removed at the next start, and is still offered
    drop(plugins);
    let plugins = start();
    assert!(plugins.plugins().is_empty());
    assert_eq!(plugins.removed_core(), removed);
    // back as it came with the app: one of its own, off
    assert_eq!(plugins.restore_core("jane.own".to_owned()), None);
    let back = plugins.plugins();
    assert_eq!(back.len(), 1);
    assert!(back[0].bundled && !back[0].on, "{:?}", back[0]);
    assert!(plugins.removed_core().is_empty());
    assert!(plugins.restore_core("jane.other".to_owned()).is_some());
    // the app's own plugins never stand in the store's list
    assert!(plugins.is_shipped("jane.own") && !plugins.is_shipped(HELLO));
    let _ = std::fs::remove_dir_all(folder);
}

// Plugins in folders of the list's repository, and pictures

const LIST_REPO: &str = "bearcraft-studios/tooncraft-plugins";
const TOOLS: &str = "org.example.tools";
const TOOLS_README: &str =
    "https://raw.githubusercontent.com/bearcraft-studios/tooncraft-plugins/HEAD/plugins/tools/README.md";
const TOOLS_SHOT: &str = "bearcraft-studios/tooncraft-plugins/HEAD/plugins/tools/screenshots/1.png";

/// A PNG's header, of 16 by 10 pixels.
fn png() -> Vec<u8> {
    [&b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR"[..], &16_u32.to_be_bytes(), &10_u32.to_be_bytes()].concat()
}

/// The list with `org.example.tools` in its folder `tools`, at `version` with `file`, its README
/// and its picture.
fn serve_folder(net: &Net, version: &str, file: &[u8]) {
    let list = json!({ "schema": 1, "plugins": [], "folders": [{
        "id": TOOLS, "name": "Tools", "author": "Bearcraft Studios", "description": "More tools.",
        "folder": "tools", "apps": ["tooncraft"], "picture": "screenshots/1.png"
    }]});
    net.answer(LIST, 200, &[], list.to_string().as_bytes());
    let url = format!("https://github.com/{LIST_REPO}/releases/download/tools-{version}/tools.craft-plugin");
    let stats = json!({ "plugins": { TOOLS: {
        "downloads": 12, "latest": version, "updated": "2026-12-20T10:00:00Z", "url": url, "size": file.len(),
        "sha256": craft_plugin_host::digest::sha256(file), "notes": "- Better.\n\n![no](screenshots/1.png)"
    }}});
    net.answer(STATS, 200, &[("ETag", &format!("\"{version}\""))], stats.to_string().as_bytes());
    net.answer(&url, 302, &[("Location", "https://release-assets.githubusercontent.com/tools")], b"");
    net.answer("https://release-assets.githubusercontent.com/tools", 200, &[], file);
    let readme = b"# Tools\n\n![The panel](screenshots/1.png)\n![away](https://example.com/a.png)\n![up](../kit/a.png)";
    net.answer(TOOLS_README, 200, &[], readme);
    net.answer(&format!("https://raw.githubusercontent.com/{TOOLS_SHOT}"), 200, &[], &png());
}

#[test]
fn a_plugin_in_a_folder_of_the_list_s_repository_shows_installs_and_updates_like_any_other() {
    let (registry, plugins, net, folder) = registry("folder");
    serve_folder(&net, "1.0.0", &plugin_file(TOOLS, "1.0.0"));
    let list = registry.refresh(true);
    assert_eq!(list.cards.len(), 1);
    let card = &list.cards[0];
    assert_eq!((card.repo.as_str(), card.picture.as_deref()), (LIST_REPO, None), "cards show no picture");
    assert_eq!((card.downloads, card.installed.as_deref()), (12, None));
    // its page: its README from its folder, its own picture and no other, its notes without any
    let page = registry.load_page(TOOLS.to_owned()).unwrap();
    assert_eq!(page.note, None);
    assert_eq!(page.version_line.as_deref(), Some("Version 1.0.0"));
    assert_eq!(page.repo_line, format!("github.com/{LIST_REPO}"));
    assert_eq!(page.repo_url, format!("https://github.com/{LIST_REPO}/tree/HEAD/plugins/tools"));
    // a folder's releases are the list repository's
    let releases = format!("https://github.com/{LIST_REPO}/releases");
    assert_eq!(page.updated_url.as_deref(), page.updated_line.as_ref().map(|_| releases.as_str()));
    assert_eq!(
        page.readme,
        [
            ReadmeBlock::Heading { level: 1, text: "Tools".to_owned() },
            ReadmeBlock::Picture { caption: "The panel".to_owned(), address: TOOLS_SHOT.to_owned() },
        ]
    );
    assert_eq!(page.notes, [ReadmeBlock::Item { depth: 0, number: None, text: "Better.".to_owned() }]);
    let picture = registry.load_picture(TOOLS_SHOT.to_owned()).unwrap();
    assert_eq!((picture.width, picture.height, picture.bytes), (16, 10, png()));
    assert_eq!(registry.load_picture("https://example.com/a.png".to_owned()), None);
    // installed, off, after the import screen
    let offered = registry.offer(TOOLS.to_owned());
    assert_eq!(offered.offer.refused, None);
    assert!(
        offered.offer.message.ends_with("From github.com/bearcraft-studios/tooncraft-plugins."),
        "{}",
        offered.offer.message
    );
    assert_eq!(registry.install(), None);
    assert!(plugins.plugins().iter().any(|p| p.id == TOOLS && !p.on));
    assert_eq!(registry.updates_known(), 0);
    assert_eq!(registry.list().cards[0].badge.as_deref(), Some("Installed"));
    // a new version, known once its page is opened, and taken from the folder's address on GitHub
    serve_folder(&net, "1.1.0", &plugin_file(TOOLS, "1.1.0"));
    let page = registry.load_page(TOOLS.to_owned()).unwrap();
    assert!(page.card.update);
    assert_eq!(page.version_line.as_deref(), Some("Version 1.1.0 (installed: 1.0.0)"));
    let offered = registry.offer_update(TOOLS.to_owned());
    assert!(offered.offer.message.contains("Version 1.1.0"), "{}", offered.offer.message);
    assert!(offered.offer.message.ends_with("From github.com/bearcraft-studios/tooncraft-plugins."));
    registry.decline();
    assert_eq!((registry.updates_known(), registry.check_updates().as_str()), (1, "1 plugin has an update."));
    let offered = registry.offer_url(format!("https://github.com/{LIST_REPO}/tree/main/plugins/tools"));
    assert!(offered.offer.message.contains("1.1.0"), "{}", offered.offer.message);
    assert_eq!(registry.install(), None);
    assert_eq!(registry.updates_known(), 0);
    // the repository as a whole is no one plugin, nor is a folder the list doesn't have
    for text in [LIST_REPO.to_owned(), format!("https://github.com/{LIST_REPO}/tree/main/plugins/kit")] {
        let offered = registry.offer_url(text);
        assert_eq!(offered.offer.refused.as_deref(), Some("This plugin isn't on the plugin list."));
    }
    // GitHub's API was never asked: its hourly allowance is for the others
    assert!(net.asked.lock().unwrap().iter().all(|u| !u.starts_with("https://api.github.com")));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_plugin_the_app_comes_with_shows_installed_and_updates_from_its_folder() {
    let folder = dir("folder-core");
    let first: &'static [u8] = Box::leak(plugin_file(TOOLS, "1.0.0").into_boxed_slice());
    let next = plugin_file(TOOLS, "1.1.0");
    let files: &'static [(&'static str, &'static [u8])] = Box::leak(Box::new([("tools", first)]));
    let start = || {
        let plugins = Plugins::kept_in(Some(format!("{folder}/plugins").into()), files);
        plugins.use_core_files(files);
        plugins
    };
    let plugins = start();
    let net = Arc::new(Net::default());
    let registry = PluginRegistry::new(plugins.clone(), format!("{folder}/plugin-store"), net.clone());
    serve_folder(&net, "1.0.0", first);
    let list = registry.refresh(true);
    assert_eq!((list.cards.len(), list.cards[0].badge.as_deref(), list.updates), (1, Some("Installed"), 0));
    assert_eq!(plugins.set_on(TOOLS.to_owned(), true), None, "its own plugins run in Restricted mode");
    // a newer one: offered with what Restricted mode does to a file the app didn't come with
    serve_folder(&net, "1.1.0", &next);
    assert_eq!(registry.refresh(true).updates, 1);
    let offered = registry.offer_update(TOOLS.to_owned());
    assert!(offered.offer.message.contains("Restricted mode is on"), "{}", offered.offer.message);
    assert_eq!(registry.install(), None);
    let page = registry.page(TOOLS.to_owned()).unwrap();
    assert!(page.restricted_note.is_some() && !page.card.update, "{page:?}");
    // the app started again with the older file of its own leaves the newer one
    drop(registry);
    drop(plugins);
    let again = start();
    assert_eq!(again.plugins()[0].version, "1.1.0");
    let _ = std::fs::remove_dir_all(folder);
}

/// Release `version` of `repo`, carrying a plugin of `id` by Sam.
fn serve_sams(net: &Net, repo: &str, id: &str, version: &str) {
    let file = plugin_file_with(id, version, json!({ "author": "Sam" }));
    let asset = format!("https://github.com/{repo}/releases/download/v{version}/sams.craft-plugin");
    let release = json!({
        "tag_name": format!("v{version}"), "published_at": "2026-12-02T10:00:00Z", "body": "",
        "assets": [{ "name": "sams.craft-plugin", "browser_download_url": asset, "size": file.len(),
            "digest": format!("sha256:{}", craft_plugin_host::digest::sha256(&file)) }]
    });
    let latest = format!("https://api.github.com/repos/{repo}/releases/latest");
    net.answer(&latest, 200, &[("ETag", &format!("\"sam-{version}\""))], release.to_string().as_bytes());
    net.answer(&asset, 200, &[], &file);
}

/// The list and the releases read again in a later second than what was read before: a release read
/// in this one is taken as it was read.
fn read_again(registry: &PluginRegistry) -> store::RegistryList {
    let read = craft_plugin_host::registry::now();
    while craft_plugin_host::registry::now() == read {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    registry.refresh(true)
}

fn version_of(plugins: &Plugins, id: &str) -> String {
    plugins.plugins().into_iter().find(|p| p.id == id).unwrap().version
}

#[test]
fn a_plugin_from_another_repository_is_never_updated_from_the_list_s_entry_of_its_id() {
    let (registry, plugins, net, folder) = registry("update-origin");
    serve(&net, "1.0.0", &plugin_file(HELLO, "1.0.0"));
    registry.refresh(true);
    // Sam's Hello, from its address: the list has a Hello of its own, Jane's
    serve_sams(&net, "sam/hello", HELLO, "1.0.0");
    assert_eq!(registry.offer_url("https://github.com/sam/hello".to_owned()).offer.refused, None);
    assert_eq!(registry.install(), None);
    // only Jane's has something newer: no update of Sam's, on the card, the page or in the count
    serve(&net, "1.5.0", &plugin_file(HELLO, "1.5.0"));
    let list = read_again(&registry);
    assert_eq!((list.updates, list.cards[0].badge.as_deref()), (0, Some("Installed")));
    let page = registry.load_page(HELLO.to_owned()).unwrap();
    assert!(!page.card.update);
    assert_eq!(registry.updates_known(), 0);
    // Sam's has too: that one, though Jane's is the newest
    serve_sams(&net, "sam/hello", HELLO, "1.1.0");
    let list = read_again(&registry);
    assert_eq!((list.updates, list.cards[0].badge.as_deref()), (1, Some("Update")));
    assert_eq!(list.unlisted_updates, [], "its page has Update");
    let offered = registry.offer_update(HELLO.to_owned());
    assert!(offered.offer.message.contains("Version 1.1.0"), "{}", offered.offer.message);
    assert!(offered.offer.message.ends_with("From github.com/sam/hello (not on the plugin list)."));
    assert_eq!(registry.install(), None);
    assert_eq!((version_of(&plugins, HELLO).as_str(), registry.updates_known()), ("1.1.0", 0));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_plugin_from_a_file_s_address_is_updated_only_from_the_repository_the_file_was_a_release_of() {
    let (registry, _plugins, net, folder) = registry("file-origin");
    serve(&net, "1.0.0", &plugin_file(HELLO, "1.0.0"));
    serve_sams(&net, "sam/hello", HELLO, "1.0.0");
    registry.refresh(true);
    let jane = "https://github.com/jane/hello/releases/download/v1.0.0/hello.craft-plugin";
    let sam = "https://github.com/sam/hello/releases/download/v1.0.0/sams.craft-plugin";
    for (address, updates) in [(sam, 0), (jane, 1)] {
        serve(&net, "1.0.0", &plugin_file(HELLO, "1.0.0"));
        assert_eq!(registry.offer_url(address.to_owned()).offer.refused, None, "{address}");
        assert_eq!(registry.install(), None);
        serve(&net, "1.5.0", &plugin_file(HELLO, "1.5.0"));
        let list = read_again(&registry);
        assert_eq!((list.updates, list.cards[0].update), (updates, updates == 1), "{address}");
        let offered = registry.offer_update(HELLO.to_owned());
        assert_eq!(offered.offer.refused.is_none(), updates == 1, "{address}");
        registry.decline();
    }
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_plugin_the_list_doesn_t_show_is_updated_from_its_own_repository() {
    const ONION: &str = "sam.onion";
    let (registry, plugins, net, folder) = registry("unlisted");
    serve(&net, "1.0.0", &plugin_file(HELLO, "1.0.0"));
    registry.refresh(true);
    serve_sams(&net, "sam/onion", ONION, "1.0.0");
    registry.offer_url("sam/onion".to_owned());
    assert_eq!(registry.install(), None);
    assert_eq!(registry.unlisted_updates(), []);
    serve_sams(&net, "sam/onion", ONION, "1.1.0");
    let list = read_again(&registry);
    let update =
        store::PluginUpdate { id: ONION.to_owned(), name: "Hello".to_owned(), versions: "1.0.0 to 1.1.0".to_owned() };
    assert_eq!((list.updates, list.unlisted_updates.as_slice()), (1, [update.clone()].as_slice()));
    assert_eq!(registry.unlisted_updates(), [update]);
    let offered = registry.offer_update(ONION.to_owned());
    assert!(offered.offer.message.ends_with("From github.com/sam/onion (not on the plugin list)."));
    assert_eq!(registry.install(), None);
    assert_eq!((version_of(&plugins, ONION).as_str(), registry.updates_known()), ("1.1.0", 0));
    // one never installed has no home to update from
    assert!(registry.offer_update("sam.nothing".to_owned()).offer.refused.is_some());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_folder_s_address_installs_that_plugin_from_the_folder_s_release_and_keeps_its_home() {
    let (registry, plugins, net, folder) = registry("folder-address");
    serve_folder(&net, "1.0.0", &plugin_file(TOOLS, "1.0.0"));
    registry.refresh(true);
    let offered = registry.offer_url(format!("https://github.com/{LIST_REPO}/tree/main/plugins/tools"));
    assert_eq!((offered.offer.refused, offered.id.as_str()), (None, TOOLS));
    assert_eq!(registry.install(), None);
    // noted as the folder's: its updates come from there
    let kept =
        craft_plugin_host::registry::Store::new(format!("{folder}/plugin-store"), package::app(), store::sources());
    let origin = kept.origin(TOOLS).unwrap();
    assert_eq!((origin.repo.as_deref(), origin.folder.as_deref()), (Some(LIST_REPO), Some("tools")));
    serve_folder(&net, "1.1.0", &plugin_file(TOOLS, "1.1.0"));
    assert_eq!(read_again(&registry).updates, 1);
    assert_eq!(registry.offer_update(TOOLS.to_owned()).offer.refused, None);
    assert_eq!(registry.install(), None);
    assert_eq!(version_of(&plugins, TOOLS), "1.1.0");
    // a release whose file isn't the list repository's own is taken from nowhere
    let away = json!({ "plugins": { TOOLS: { "latest": "1.2.0", "updated": "2026-12-21T10:00:00Z", "size": 9,
        "url": "https://github.com/mallory/tools/releases/download/tools-1.2.0/tools.craft-plugin",
        "sha256": "0".repeat(64) } } });
    net.answer(STATS, 200, &[("ETag", "\"away\"")], away.to_string().as_bytes());
    registry.refresh(true);
    assert!(registry.offer_update(TOOLS.to_owned()).offer.refused.is_some());
    assert!(net.asked.lock().unwrap().iter().all(|u| !u.contains("mallory")));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_downloads_file_that_doesn_t_read_isn_t_kept_in_place_of_the_last_good_one() {
    let (registry, _plugins, net, folder) = registry("bad-stats");
    serve_folder(&net, "1.0.0", &plugin_file(TOOLS, "1.0.0"));
    registry.refresh(true);
    net.answer(STATS, 200, &[("ETag", "\"broken\"")], b"<html>try again later</html>");
    registry.refresh(true);
    let page = registry.load_page(TOOLS.to_owned()).unwrap();
    assert_eq!((page.version_line.as_deref(), page.card.downloads), (Some("Version 1.0.0"), 12));
    assert_eq!(registry.offer(TOOLS.to_owned()).offer.refused, None);
    // read again as it is good again
    serve_folder(&net, "1.1.0", &plugin_file(TOOLS, "1.1.0"));
    registry.refresh(true);
    assert_eq!(registry.page(TOOLS.to_owned()).unwrap().version_line.as_deref(), Some("Version 1.1.0"));
    let _ = std::fs::remove_dir_all(folder);
}
