//! The plugin store: the list read with its bad entries skipped, Browse's filter, search and sort,
//! releases and their plugin file, Install from URL, the network's rules, the folder kept (offline,
//! ETags), downloads checked, updates, and README blocks. Every request goes to a fake network: a
//! map of addresses to answers, as a local server would give them.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::json;

use super::readme::{Block, Kind, Run, blocks, inline, web_address};
use super::*;

fn procraft() -> App {
    App::new("procraft", "ProCraft", "0.0.9-beta")
}

fn tooncraft() -> App {
    App::new("tooncraft", "ToonCraft", "0.3.0")
}

fn entry_json(id: &str, repo: &str) -> Value {
    json!({
        "id": id, "name": format!("Plugin {id}"), "author": "Jane", "description": "Does a thing.",
        "repo": repo, "apps": ["procraft", "tooncraft"]
    })
}

fn list_of(entries: Vec<Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({ "schema": 1, "plugins": entries })).unwrap()
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("craft-registry-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A network of fixed answers by address, as a local server would give them, which notes every
/// request; an address it doesn't know answers 404, and while it is `down` nothing answers.
#[derive(Default)]
struct Net {
    answers: Mutex<BTreeMap<String, Response>>,
    asked: Mutex<Vec<Request>>,
    down: Mutex<bool>,
}

impl Net {
    fn answer(&self, url: &str, status: u16, headers: &[(&str, &str)], body: &[u8]) {
        let headers = headers.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect();
        let response = Response { status, headers, body: body.to_vec(), error: None };
        self.answers.lock().unwrap().insert(url.to_owned(), response);
    }

    fn fetch(&self, request: Request) -> Response {
        self.asked.lock().unwrap().push(request.clone());
        if *self.down.lock().unwrap() {
            return Response { error: Some("no network".to_owned()), ..Response::default() };
        }
        // an ETag asked again that the answer still has: unchanged
        let answer = self.answers.lock().unwrap().get(&request.url).cloned();
        match answer {
            Some(answer) => {
                let asked_tag = request.headers.iter().find(|(n, _)| n == "If-None-Match").map(|(_, v)| v.clone());
                let tag = answer.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("etag")).map(|(_, v)| v.clone());
                if asked_tag.is_some() && asked_tag == tag {
                    Response { status: 304, headers: answer.headers, body: Vec::new(), error: None }
                } else {
                    answer
                }
            }
            None => Response { status: 404, ..Response::default() },
        }
    }

    fn asked(&self) -> Vec<Request> {
        self.asked.lock().unwrap().clone()
    }

    fn forget_asked(&self) {
        self.asked.lock().unwrap().clear();
    }
}

#[test]
fn the_list_keeps_its_good_entries_and_skips_each_bad_one_saying_why() {
    let mut bad_apps = entry_json("jane.a3", "jane/a3");
    bad_apps["apps"] = json!([]);
    let mut bad_version = entry_json("jane.a4", "jane/a4");
    bad_version["minAppVersion"] = json!("soon");
    let mut bad_tags = entry_json("jane.a5", "jane/a5");
    bad_tags["tags"] = json!(["Has Spaces"]);
    let mut long_name = entry_json("jane.a6", "jane/a6");
    long_name["name"] = json!("n".repeat(61));
    let mut hidden = entry_json("jane.a7", "jane/a7");
    hidden["description"] = json!("Looks\u{202e}fine");
    let mut good = entry_json("jane.good", "jane/good");
    good["minAppVersion"] = json!({ "procraft": "0.0.9", "tooncraft": "0.4.0" });
    good["tags"] = json!(["layers", "guides-2"]);
    good["later"] = json!("a field a later list adds");
    let list = list_of(vec![
        good,
        json!("not an entry"),
        entry_json("Jane.Upper", "jane/upper"),
        entry_json("procraft.mine", "jane/mine"),
        bad_apps,
        bad_version,
        bad_tags,
        long_name,
        hidden,
        entry_json("jane.repo", "jane/a/b"),
        entry_json("jane.good", "jane/other"),
        entry_json("jane.other", "JANE/GOOD"),
        entry_json("jane.second", "jane/second"),
    ]);
    let registry = read_list(&list, LIST_REPO).unwrap();
    let ids: Vec<&str> = registry.entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["jane.good", "jane.second"]);
    let good = &registry.entries[0];
    assert_eq!(good.needs("procraft"), Some("0.0.9"));
    assert_eq!(good.needs("tooncraft"), Some("0.4.0"));
    assert_eq!(good.tags, ["layers", "guides-2"]);
    assert_eq!(registry.entries[1].at, 12);
    let why: Vec<Why> = registry.skipped.iter().map(|s| s.why).collect();
    assert_eq!(
        why,
        [
            Why::NotAnEntry,
            Why::Id,
            Why::Id,
            Why::Apps,
            Why::MinAppVersion,
            Why::Tags,
            Why::Name,
            Why::Description,
            Why::Repo,
            Why::SameId,
            Why::SameRepo,
        ]
    );
    assert_eq!(registry.skipped[1].id.as_deref(), Some("Jane.Upper"));
    // a bare array reads the same; what isn't the list is refused whole
    let bare = serde_json::to_vec(&json!([entry_json("jane.good", "jane/good")])).unwrap();
    assert_eq!(read_list(&bare, LIST_REPO).unwrap().entries.len(), 1);
    assert_eq!(read_list(b"{not json", LIST_REPO).unwrap_err(), Problem::Unreadable);
    assert_eq!(read_list(b"{\"plugins\": 3}", LIST_REPO).unwrap_err(), Problem::Unreadable);
    assert_eq!(read_list(&vec![b' '; MOST_LIST + 1], LIST_REPO).unwrap_err(), Problem::TooBig);
}

#[test]
fn the_downloads_file_reads_what_it_can() {
    let stats = json!({
        "schema": 1, "updated": "2026-12-14T03:00:00Z",
        "plugins": {
            "jane.a": { "downloads": 12, "latest": "v1.2.0", "updated": "2026-12-01T10:00:00Z" },
            "jane.b": { "downloads": "many", "latest": "soon", "updated": "yesterday" },
            "NOT AN ID": { "downloads": 5 }
        }
    });
    let stats = read_stats(&serde_json::to_vec(&stats).unwrap());
    assert_eq!(stats.updated.as_deref(), Some("2026-12-14T03:00:00Z"));
    assert_eq!(
        stats.plugins["jane.a"],
        Counted {
            downloads: 12,
            latest: Some("1.2.0".to_owned()),
            updated: Some("2026-12-01T10:00:00Z".to_owned()),
            ..Counted::default()
        }
    );
    assert_eq!(stats.plugins["jane.b"], Counted::default());
    assert_eq!(stats.plugins.len(), 2);
    assert_eq!(read_stats(b"nonsense"), Stats::default());
}

fn browse_list() -> (Registry, Stats) {
    let mut old = entry_json("jane.old", "jane/old");
    old["minAppVersion"] = json!("9.0.0");
    let mut toon = entry_json("jane.toon", "jane/toon");
    toon["apps"] = json!(["tooncraft"]);
    let mut grid = entry_json("jane.grid", "jane/grid");
    grid["name"] = json!("Grid Tools");
    grid["tags"] = json!(["layers"]);
    let mut brush = entry_json("sam.brush", "sam/brush");
    brush["name"] = json!("brush pack");
    brush["author"] = json!("Sam");
    let mut zoom = entry_json("kim.zoom", "kim/zoom");
    zoom["name"] = json!("Zoom");
    zoom["minAppVersion"] = json!({ "procraft": "0.0.9" });
    let list = list_of(vec![grid, brush, old, toon, zoom, entry_json("jane.bundled", "jane/bundled")]);
    let stats = json!({ "plugins": {
        "jane.grid": { "downloads": 10, "latest": "1.1.0", "updated": "2026-11-01T00:00:00Z" },
        "sam.brush": { "downloads": 50, "updated": "2026-12-01T00:00:00Z" },
        "kim.zoom": { "downloads": 10 }
    }});
    (read_list(&list, LIST_REPO).unwrap(), read_stats(&serde_json::to_vec(&stats).unwrap()))
}

fn ids(shown: &[Listing]) -> Vec<&str> {
    shown.iter().map(|l| l.entry.id.as_str()).collect()
}

#[test]
fn browse_lists_what_runs_in_this_app_and_version_found_and_sorted() {
    let (registry, stats) = browse_list();
    let installed = [
        Installed { id: "jane.grid".to_owned(), version: "1.0.0".to_owned(), apps_own: false },
        Installed { id: "jane.bundled".to_owned(), version: "1.0.0".to_owned(), apps_own: true },
    ];
    let none = BTreeMap::new();
    let shown = |app: &App, query: &str, sort: Sort| {
        let browse = Browse { query: query.to_owned(), sort, ..Browse::default() };
        listings(&registry, &stats, &none, app, &installed, &browse)
    };
    // too new for this app, made for another, or one of the app's own: not listed
    assert_eq!(ids(&shown(&procraft(), "", Sort::Downloads)), ["sam.brush", "jane.grid", "kim.zoom"]);
    assert_eq!(ids(&shown(&procraft(), "", Sort::Name)), ["sam.brush", "jane.grid", "kim.zoom"]);
    assert_eq!(ids(&shown(&procraft(), "", Sort::Updated)), ["sam.brush", "jane.grid", "kim.zoom"]);
    assert_eq!(ids(&shown(&procraft(), "", Sort::Listed)), ["kim.zoom", "sam.brush", "jane.grid"]);
    // only what is installed
    let browse = Browse { installed_only: true, ..Browse::default() };
    assert_eq!(ids(&listings(&registry, &stats, &none, &procraft(), &installed, &browse)), ["jane.grid"]);
    // one or the other, with a search and an order
    let by = |show: Show, query: &str, then: Option<&[&str]>| {
        let installed_then = then.map(|ids| ids.iter().map(|id| (*id).to_owned()).collect());
        let browse = Browse { query: query.to_owned(), show, installed_then, ..Browse::default() };
        listings(&registry, &stats, &none, &procraft(), &installed, &browse)
    };
    assert_eq!(ids(&by(Show::All, "", None)), ["sam.brush", "jane.grid", "kim.zoom"]);
    assert_eq!(ids(&by(Show::Installed, "", None)), ["jane.grid"]);
    assert_eq!(ids(&by(Show::NotInstalled, "", None)), ["sam.brush", "kim.zoom"]);
    assert_eq!(ids(&by(Show::NotInstalled, "kim", None)), ["kim.zoom"]);
    assert!(by(Show::Installed, "kim", None).is_empty());
    // as they were when the list was come to: one removed since and one installed since keep their places
    let then = Some(&["sam.brush"][..]);
    assert_eq!(ids(&by(Show::Installed, "", then)), ["sam.brush"]);
    let left = by(Show::NotInstalled, "", then);
    assert_eq!(ids(&left), ["jane.grid", "kim.zoom"]);
    assert!(left[0].installed.is_some(), "its card says what it is now");
    // a version too old for one of them
    let older = App::new("procraft", "ProCraft", "0.0.8");
    assert_eq!(ids(&shown(&older, "", Sort::Name)), ["sam.brush", "jane.grid"]);
    // the other app sees its own and not the one only this app runs
    assert_eq!(ids(&shown(&tooncraft(), "", Sort::Name)), ["sam.brush", "jane.grid", "jane.toon", "kim.zoom"]);
    // a build of its own (no version) sees everything its app runs
    let own_build = App::new("procraft", "ProCraft", "dev");
    assert_eq!(shown(&own_build, "", Sort::Name).len(), 4);
    // search: every word, in any field, any case
    assert_eq!(ids(&shown(&procraft(), "GRID", Sort::Name)), ["jane.grid"]);
    assert_eq!(ids(&shown(&procraft(), "layers", Sort::Name)), ["jane.grid"]);
    assert_eq!(ids(&shown(&procraft(), "sam pack", Sort::Name)), ["sam.brush"]);
    assert_eq!(ids(&shown(&procraft(), "jane", Sort::Name)), ["jane.grid", "kim.zoom"]);
    assert!(shown(&procraft(), "grid nothing", Sort::Name).is_empty());
    // installed, and its update from the downloads file
    let grid = shown(&procraft(), "grid", Sort::Name).remove(0);
    assert_eq!(
        (grid.installed.as_deref(), grid.latest.as_deref(), grid.update, grid.downloads),
        (Some("1.0.0"), Some("1.1.0"), true, 10)
    );
    // a release read knows better than the downloads file
    let read: BTreeMap<String, (String, Option<String>)> =
        [("jane.grid".to_owned(), ("1.0.0".to_owned(), Some("2026-12-10T00:00:00Z".to_owned())))].into();
    let browse = Browse { query: "grid".to_owned(), ..Browse::default() };
    let grid = listings(&registry, &stats, &read, &procraft(), &installed, &browse).remove(0);
    assert!(!grid.update);
    assert_eq!(grid.updated.as_deref(), Some("2026-12-10T00:00:00Z"));
}

#[test]
fn recently_updated_puts_those_without_a_release_last_the_most_recently_listed_first() {
    let list = list_of(vec![
        entry_json("a.first", "a/first"),
        entry_json("a.second", "a/second"),
        entry_json("a.third", "a/third"),
    ]);
    let registry = read_list(&list, LIST_REPO).unwrap();
    let stats = read_stats(br#"{"plugins": {"a.first": {"updated": "2026-01-01T00:00:00Z"}}}"#);
    let browse = Browse { sort: Sort::Updated, ..Browse::default() };
    let shown = listings(&registry, &stats, &BTreeMap::new(), &procraft(), &[], &browse);
    assert_eq!(ids(&shown), ["a.first", "a.third", "a.second"]);
}

#[test]
fn versions_compare_by_their_numbers_and_tags_lose_their_v() {
    assert_eq!(tag_version("v1.2.0").as_deref(), Some("1.2.0"));
    assert_eq!(tag_version(" 1.10.0 ").as_deref(), Some("1.10.0"));
    assert_eq!(tag_version("release-one"), None);
    assert!(newer("1.10.0", "1.9.0"));
    assert!(!newer("1.9.0", "1.10.0"));
    assert!(!newer("1.0.0", "1.0.0"));
    assert!(!newer("soon", "1.0.0"));
}

fn release_json(tag: &str, assets: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "tag_name": tag, "published_at": "2026-12-02T09:30:00Z", "body": "Fixed a thing.\r\nAnd \u{202e}another.",
        "draft": false, "prerelease": false, "assets": assets
    }))
    .unwrap()
}

#[test]
fn a_release_s_plugin_file_is_its_craft_plugin_else_this_app_s_older_name() {
    let asset = |name: &str| json!({ "name": name, "browser_download_url": format!("https://github.com/j/r/releases/download/v1/{name}"), "size": 10 });
    let mut digested = asset("grid.craft-plugin");
    digested["digest"] = json!(format!("sha256:{}", "AB".repeat(32)));
    let release = read_release(
        &release_json(
            "v1.2.0",
            json!([asset("notes.txt"), asset("grid.tooncraft-plugin"), asset("grid.procraft-plugin"), digested]),
        ),
        &procraft(),
    )
    .unwrap();
    assert_eq!(release.version, "1.2.0");
    assert_eq!(release.published.as_deref(), Some("2026-12-02T09:30:00Z"));
    assert_eq!(release.notes, "Fixed a thing.\nAnd another.");
    let chosen = release.asset.unwrap();
    assert_eq!(chosen.name, "grid.craft-plugin");
    assert_eq!(chosen.sha256, Some("ab".repeat(32)));
    // without one: this app's older name, then any
    let older = json!([asset("grid.tooncraft-plugin"), asset("grid.procraft-plugin")]);
    assert_eq!(
        read_release(&release_json("1.0.0", older.clone()), &procraft()).unwrap().asset.unwrap().name,
        "grid.procraft-plugin"
    );
    assert_eq!(
        read_release(&release_json("1.0.0", older), &tooncraft()).unwrap().asset.unwrap().name,
        "grid.tooncraft-plugin"
    );
    // none, or one not over https: no plugin file
    let plain = json!([{ "name": "a.craft-plugin", "browser_download_url": "http://example.com/a.craft-plugin" }]);
    assert_eq!(read_release(&release_json("1.0.0", plain), &procraft()).unwrap().asset, None);
    assert_eq!(read_release(&release_json("1.0.0", json!([asset("a.zip")])), &procraft()).unwrap().asset, None);
    assert_eq!(read_release(b"[]", &procraft()).unwrap_err(), Problem::Unreadable);
}

#[test]
fn install_from_url_takes_a_repository_or_a_file_s_address() {
    let repo = |r: &str| Ok(Source::Repo(r.to_owned()));
    let file = |f: &str| Ok(Source::File(f.to_owned()));
    assert_eq!(source_of(" jane/grid-tools "), repo("jane/grid-tools"));
    assert_eq!(source_of("https://github.com/jane/grid-tools"), repo("jane/grid-tools"));
    assert_eq!(source_of("github.com/jane/grid-tools.git"), repo("jane/grid-tools"));
    assert_eq!(source_of("https://github.com/jane/grid-tools/tree/main/src?x=1"), repo("jane/grid-tools"));
    assert_eq!(
        source_of("https://github.com/jane/grid/releases/download/v1/grid.craft-plugin"),
        file("https://github.com/jane/grid/releases/download/v1/grid.craft-plugin")
    );
    assert_eq!(source_of("https://example.com/x.craft-plugin"), file("https://example.com/x.craft-plugin"));
    assert_eq!(source_of("http://localhost:8080/x.craft-plugin"), file("http://localhost:8080/x.craft-plugin"));
    assert_eq!(source_of("http://example.com/x.craft-plugin"), Err(Problem::NotHttps));
    for wrong in ["", "jane", "example.com/x.craft-plugin", "https://github.com/jane", "ftp://example.com/a", "a b/c"] {
        assert_eq!(source_of(wrong), Err(Problem::NotAnAddress), "{wrong}");
    }
}

#[test]
fn the_store_reads_https_only_follows_redirects_it_may_and_caps_what_it_reads() {
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    let app = procraft();
    let github: Vec<String> = GITHUB_HOSTS.iter().map(|h| (*h).to_owned()).collect();
    assert_eq!(get(&app, "http://example.com/a", &[], &[], 10, &fetch), Err(Problem::NotHttps));
    assert!(net.asked().is_empty(), "nothing was asked of the network");
    net.answer("http://127.0.0.1:9/a", 200, &[], b"here");
    assert_eq!(get(&app, "http://127.0.0.1:9/a", &[], &[], 10, &fetch).unwrap().body, b"here");
    // who asks goes with every request
    assert!(net.asked()[0].headers.iter().any(|(n, v)| n == "User-Agent" && v.starts_with("procraft/0.0.9-beta")));
    // a redirect: followed to GitHub's hosts, never to http nor elsewhere
    net.answer("https://github.com/j/r/a", 302, &[("Location", "https://objects.githubusercontent.com/a")], b"");
    net.answer("https://objects.githubusercontent.com/a", 200, &[], b"file");
    assert_eq!(get(&app, "https://github.com/j/r/a", &[], &github, 10, &fetch).unwrap().body, b"file");
    net.answer("https://github.com/j/r/b", 302, &[("Location", "http://objects.githubusercontent.com/a")], b"");
    assert_eq!(get(&app, "https://github.com/j/r/b", &[], &github, 10, &fetch), Err(Problem::NotHttps));
    net.answer("https://github.com/j/r/c", 302, &[("Location", "https://evil.example/a")], b"");
    assert_eq!(get(&app, "https://github.com/j/r/c", &[], &github, 10, &fetch), Err(Problem::Redirected));
    // too much, and no answer
    assert_eq!(get(&app, "https://objects.githubusercontent.com/a", &[], &[], 3, &fetch), Err(Problem::TooBig));
    *net.down.lock().unwrap() = true;
    assert!(matches!(get(&app, "https://x.example/", &[], &[], 3, &fetch), Err(Problem::Unreachable(_))));
}

/// The app's own list on GitHub, and where its two files are read.
const LIST_REPO: &str = "bearcraft-studios/procraft-plugins";
const LIST: &str = "https://raw.githubusercontent.com/bearcraft-studios/procraft-plugins/main/plugins.json";
const STATS: &str = "https://raw.githubusercontent.com/bearcraft-studios/procraft-plugins/main/stats.json";

/// A store in a folder of its own, its list at the fake network's GitHub addresses.
fn store(name: &str) -> (Store, PathBuf) {
    let folder = dir(name);
    (Store::new(folder.join("plugin-store"), procraft(), Sources::github(LIST_REPO)), folder)
}

#[test]
fn each_app_reads_the_list_and_its_downloads_from_its_own_repository() {
    // the addresses are the app's list repository's, on its main branch
    let procraft_list = Sources::github(LIST_REPO);
    assert_eq!((procraft_list.list.as_str(), procraft_list.stats.as_str()), (LIST, STATS));
    let tooncraft_list = Sources::github("bearcraft-studios/tooncraft-plugins");
    assert_eq!(
        (tooncraft_list.list.as_str(), tooncraft_list.stats.as_str()),
        (
            "https://raw.githubusercontent.com/bearcraft-studios/tooncraft-plugins/main/plugins.json",
            "https://raw.githubusercontent.com/bearcraft-studios/tooncraft-plugins/main/stats.json"
        )
    );
    // GitHub's API, files and hosts, whichever the list
    assert_eq!((procraft_list.api.as_str(), procraft_list.raw.as_str()), (API, RAW));
    assert_eq!(procraft_list.hosts, tooncraft_list.hosts);
    assert_eq!(procraft_list.hosts, GITHUB_HOSTS);
    // a store reads the list it is given and its downloads, nothing else
    let folder = dir("own-list");
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    net.answer(&tooncraft_list.list, 200, &[], &list_of(vec![entry_json("jane.a", "jane/a")]));
    net.answer(&tooncraft_list.stats, 200, &[], br#"{"plugins": {"jane.a": {"downloads": 3}}}"#);
    let tooncraft_store = Store::new(folder.join("tooncraft"), tooncraft(), tooncraft_list.clone());
    let read = tooncraft_store.refresh(10, true, &fetch);
    assert_eq!(read.problem, None);
    assert_eq!(read.catalogue.map(|c| c.stats.plugins["jane.a"].downloads), Some(3));
    let asked: Vec<String> = net.asked().into_iter().map(|r| r.url).collect();
    assert_eq!(asked, [tooncraft_list.list.clone(), tooncraft_list.stats.clone()]);
    // the other app's store asks its own list, which isn't there: the first app's isn't read
    net.forget_asked();
    let procraft_store = Store::new(folder.join("procraft"), procraft(), procraft_list);
    let other = procraft_store.refresh(10, true, &fetch);
    assert_eq!((other.catalogue, other.problem), (None, Some(Problem::NotFound)));
    let asked: Vec<String> = net.asked().into_iter().map(|r| r.url).collect();
    assert_eq!(asked, [LIST]);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn the_list_is_kept_read_again_with_its_etag_and_shown_offline() {
    let (store, folder) = store("offline");
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    // never read and offline: nothing to show, and why
    *net.down.lock().unwrap() = true;
    let first = store.refresh(1000, false, &fetch);
    assert_eq!(first.catalogue, None);
    assert!(matches!(first.problem, Some(Problem::Unreachable(_))));
    *net.down.lock().unwrap() = false;
    net.answer(LIST, 200, &[("ETag", "\"v1\"")], &list_of(vec![entry_json("jane.a", "jane/a")]));
    net.answer(STATS, 200, &[], br#"{"plugins": {"jane.a": {"downloads": 7}}}"#);
    let read = store.refresh(1000, false, &fetch);
    assert_eq!(read.problem, None);
    let catalogue = read.catalogue.unwrap();
    assert_eq!(catalogue.registry.entries.len(), 1);
    assert_eq!(catalogue.stats.plugins["jane.a"].downloads, 7);
    assert_eq!(store.kept(), Some(catalogue.clone()));
    // under an hour old, opening Browse reads nothing
    net.forget_asked();
    assert_eq!(store.refresh(1000 + LIST_AGE - 1, false, &fetch).catalogue, Some(catalogue.clone()));
    assert!(net.asked().is_empty());
    // older, or Refresh: read again with its ETag, and unchanged it stays
    let again = store.refresh(1000 + LIST_AGE, false, &fetch);
    assert_eq!(again.catalogue.as_ref().map(|c| &c.registry), Some(&catalogue.registry));
    assert!(net.asked()[0].headers.contains(&("If-None-Match".to_owned(), "\"v1\"".to_owned())));
    // offline: the list kept, and why
    *net.down.lock().unwrap() = true;
    let offline = store.refresh(9999, true, &fetch);
    assert_eq!(offline.catalogue.map(|c| c.registry), Some(catalogue.registry.clone()));
    assert!(matches!(offline.problem, Some(Problem::Unreachable(_))));
    // a list that doesn't read never takes the place of the good one
    *net.down.lock().unwrap() = false;
    net.answer(LIST, 200, &[("ETag", "\"v2\"")], b"{damaged");
    let damaged = store.refresh(10_000, true, &fetch);
    assert_eq!(damaged.problem, Some(Problem::Unreadable));
    assert_eq!(damaged.catalogue.map(|c| c.registry), Some(catalogue.registry));
    // the server's errors are said as what they are
    net.answer(LIST, 500, &[], b"");
    assert_eq!(store.refresh(10_001, true, &fetch).problem, Some(Problem::Status(500)));
    let _ = std::fs::remove_dir_all(folder);
}

/// A downloads file cut short never takes the place of the good one, nor its ETag; and one kept by an
/// earlier version of the app, with its ETag, is asked for whole again.
#[test]
fn a_downloads_file_that_does_not_read_is_never_kept_and_one_kept_before_is_read_again() {
    let (store, folder) = store("stats-short");
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    let whole = br#"{"plugins": {"jane.a": {"downloads": 7}}}"#;
    net.answer(LIST, 200, &[("ETag", "\"v1\"")], &list_of(vec![entry_json("jane.a", "jane/a")]));
    net.answer(STATS, 200, &[("ETag", "\"s1\"")], whole);
    assert_eq!(store.refresh(1000, true, &fetch).problem, None);
    let downloads = |c: Option<Catalogue>| c.unwrap().stats.plugins.get("jane.a").map(|p| p.downloads);
    for bad in [&whole[..20], b"", b"[]", b"{}", b"<html>"] {
        net.answer(STATS, 200, &[("ETag", "\"s2\"")], bad);
        assert_eq!(store.stats_again(1001, &fetch), None);
        assert_eq!(downloads(store.refresh(1001, true, &fetch).catalogue), Some(7), "{bad:?}");
        assert_eq!(downloads(store.kept()), Some(7));
    }
    // asked with the good one's ETag still, so the whole file comes once it is there
    net.answer(STATS, 200, &[("ETag", "\"s2\"")], br#"{"plugins": {"jane.a": {"downloads": 8}}}"#);
    assert_eq!(downloads(store.refresh(1002, true, &fetch).catalogue), Some(8));
    // cut short on the disk under the ETag the server still has
    std::fs::write(store.folder.join(super::STATS), &whole[..20]).unwrap();
    assert_eq!(downloads(store.refresh(1003, true, &fetch).catalogue), Some(8));
    assert_eq!(downloads(store.kept()), Some(8));
    // whole again, its ETag is asked with: unchanged
    assert_eq!(store.stats_again(1004, &fetch), None);
    let _ = std::fs::remove_dir_all(folder);
}

const REPO_RELEASE: &str = "https://api.github.com/repos/jane/grid/releases/latest";
const ASSET: &str = "https://github.com/jane/grid/releases/download/v1.1.0/grid.craft-plugin";

/// A release of `jane/grid` at `version`, its plugin file `file` at [`ASSET`] (redirected to
/// GitHub's download host), with its size and SHA-256 as given.
fn release_of(net: &Net, version: &str, file: &[u8], size: usize, sha: &str) {
    let asset = json!([{
        "name": "grid.craft-plugin", "browser_download_url": ASSET, "size": size, "digest": format!("sha256:{sha}")
    }]);
    // (a release changed is a new ETag)
    net.answer(REPO_RELEASE, 200, &[("ETag", &format!("\"{version}-{size}-{sha}\""))], &release_json(version, asset));
    net.answer(ASSET, 302, &[("Location", "https://release-assets.githubusercontent.com/grid")], b"");
    net.answer("https://release-assets.githubusercontent.com/grid", 200, &[], file);
}

#[test]
fn a_download_is_checked_by_its_size_its_sha256_and_who_it_says_it_is() {
    let (store, folder) = store("download");
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    let file = b"a plugin file".to_vec();
    let sha = crate::digest::sha256(&file);
    release_of(&net, "v1.1.0", &file, file.len(), &sha);
    let source = Source::Repo("jane/grid".to_owned());
    let got = store.download(&source, Some("jane.grid"), true, 50, &fetch).unwrap();
    assert_eq!(got.bytes, file);
    assert_eq!(
        got.origin,
        Origin {
            repo: Some("jane/grid".to_owned()),
            folder: None,
            url: ASSET.to_owned(),
            version: Some("1.1.0".to_owned()),
            sha256: sha.clone(),
            listed: true
        }
    );
    assert_eq!(got.check_id("jane.grid"), Ok(()));
    assert_eq!(got.check_id("mallory.grid"), Err(Problem::OtherPlugin));
    // the release says another size, or another SHA-256: refused
    release_of(&net, "v1.1.0", &file, file.len() + 1, &sha);
    assert_eq!(store.download(&source, None, true, 60, &fetch), Err(Problem::Size));
    release_of(&net, "v1.1.0", &file, file.len(), &"0".repeat(64));
    assert_eq!(store.download(&source, None, true, 70, &fetch), Err(Problem::Digest));
    // a listed plugin's file goes nowhere but GitHub; one from a repository off the list may
    net.answer(ASSET, 302, &[("Location", "https://cdn.example.com/grid")], b"");
    net.answer("https://cdn.example.com/grid", 200, &[], &file);
    release_of(&net, "v1.1.0", &file, file.len(), &sha);
    net.answer(ASSET, 302, &[("Location", "https://cdn.example.com/grid")], b"");
    assert_eq!(store.download(&source, None, true, 80, &fetch), Err(Problem::Redirected));
    assert!(store.download(&source, None, false, 90, &fetch).is_ok());
    // a release without a plugin file, and no release at all
    net.answer(REPO_RELEASE, 200, &[], &release_json("v2.0.0", json!([])));
    assert_eq!(store.download(&source, None, true, 100, &fetch), Err(Problem::NoPluginFile));
    net.answer(REPO_RELEASE, 404, &[], b"");
    assert_eq!(store.download(&source, None, true, 110, &fetch), Err(Problem::NotFound));
    // GitHub's allowance spent
    net.answer(REPO_RELEASE, 403, &[("X-RateLimit-Remaining", "0")], b"");
    assert_eq!(store.download(&source, None, true, 120, &fetch), Err(Problem::RateLimited));
    // a file's own address: no release, so no size or SHA-256 to hold it to
    net.answer("https://example.com/x.craft-plugin", 200, &[], &file);
    let got = store
        .download(&Source::File("https://example.com/x.craft-plugin".to_owned()), None, false, 130, &fetch)
        .unwrap();
    assert_eq!((got.origin.repo, got.origin.version, got.origin.sha256), (None, None, sha));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn updates_come_from_where_a_plugin_came_from_else_its_listing() {
    let (store, folder) = store("updates");
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    let file = b"file".to_vec();
    release_of(&net, "v1.1.0", &file, file.len(), &crate::digest::sha256(&file));
    net.answer(
        LIST,
        200,
        &[],
        &list_of(vec![entry_json("jane.grid", "jane/grid"), entry_json("jane.own", "jane/own")]),
    );
    let catalogue = store.refresh(10, true, &fetch).catalogue.unwrap();
    let installed = vec![
        Installed { id: "jane.grid".to_owned(), version: "1.0.0".to_owned(), apps_own: false },
        Installed { id: "jane.own".to_owned(), version: "0.1.0".to_owned(), apps_own: true },
        Installed { id: "kim.url".to_owned(), version: "2.0.0".to_owned(), apps_own: false },
    ];
    // nothing read yet: none known
    assert!(store.kept_updates(Some(&catalogue), &installed).is_empty());
    let found = store.check_updates(Some(&catalogue), &installed, 20, RELEASE_AGE, &fetch);
    let update = Update {
        id: "jane.grid".to_owned(),
        installed: "1.0.0".to_owned(),
        latest: "1.1.0".to_owned(),
        repo: "jane/grid".to_owned(),
    };
    assert_eq!(found, std::slice::from_ref(&update));
    // known from then on without the network, and its card in Browse says so
    *net.down.lock().unwrap() = true;
    assert_eq!(store.kept_updates(Some(&catalogue), &installed), [update]);
    let card = store
        .listings(&catalogue, &installed, &Browse::default())
        .into_iter()
        .find(|l| l.entry.id == "jane.grid")
        .unwrap();
    assert!(card.update && card.latest.as_deref() == Some("1.1.0"));
    // the app's own plugins are never the store's: none for it, though listed
    let own = Browse { query: "own".to_owned(), ..Browse::default() };
    assert!(store.listings(&catalogue, &installed, &own).is_empty());
    *net.down.lock().unwrap() = false;
    // within its age, a release isn't read again
    net.forget_asked();
    store.check_updates(Some(&catalogue), &installed, 30, RELEASE_AGE, &fetch);
    assert!(net.asked().is_empty());
    // one installed from a repository off the list gets updates from there
    net.answer("https://api.github.com/repos/kim/url/releases/latest", 200, &[], &release_json("2.1.0", json!([])));
    store.installed(
        "kim.url",
        Origin {
            repo: Some("kim/url".to_owned()),
            folder: None,
            url: "u".to_owned(),
            version: None,
            sha256: String::new(),
            listed: false,
        },
    );
    let found = store.check_updates(Some(&catalogue), &installed, 40, RELEASE_AGE, &fetch);
    assert_eq!(found.iter().map(|u| u.id.as_str()).collect::<Vec<_>>(), ["jane.grid", "kim.url"]);
    // removed, it is forgotten
    store.forget("kim.url");
    assert_eq!(store.origin("kim.url"), None);
    assert_eq!(store.kept_updates(Some(&catalogue), &installed).len(), 1);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_release_and_a_readme_are_shown_from_what_is_kept_offline() {
    let (store, folder) = store("kept");
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    release_of(&net, "v1.1.0", b"f", 1, &crate::digest::sha256(b"f"));
    net.answer(
        "https://raw.githubusercontent.com/jane/grid/HEAD/README.md",
        200,
        &[("ETag", "\"r1\"")],
        b"# Grid\r\nLines.",
    );
    assert_eq!(store.readme(&Home::of_repo("jane/grid"), 5, &fetch).unwrap(), "# Grid\nLines.");
    assert_eq!(store.release("jane/grid", 5, 0, false, &fetch).unwrap().version, "1.1.0");
    // unchanged: asked with its ETag, answered from what is kept
    assert_eq!(store.readme(&Home::of_repo("jane/grid"), 6, &fetch).unwrap(), "# Grid\nLines.");
    assert!(net.asked().last().unwrap().headers.contains(&("If-None-Match".to_owned(), "\"r1\"".to_owned())));
    *net.down.lock().unwrap() = true;
    assert_eq!(store.readme(&Home::of_repo("jane/grid"), 7, &fetch).unwrap(), "# Grid\nLines.");
    assert_eq!(store.release("jane/grid", 7, 0, false, &fetch).unwrap().version, "1.1.0");
    // fresh only (an install): offline is offline
    assert!(matches!(store.release("jane/grid", 7, 0, true, &fetch), Err(Problem::Unreachable(_))));
    // never read: nothing
    assert!(store.readme(&Home::of_repo("jane/other"), 7, &fetch).is_err());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_readme_reads_into_blocks_of_plain_words() {
    let md = "Grid Tools\n==========\n\n<p align=\"center\"><img src=\"x.png\"></p>\n\n\
        Adds **grid** layers and `a panel` with [its docs](https://example.com) ![shot](s.png).\nA second line.\n\n\
        ## Install ##\n\n- one\n  - two with snake_case_name\n1. first\n2) second\n- [x] done\n\n> said\n> twice\n\n\
        ```rust\nlet a = 1;\n\n```\n---\n| a | b |\n|---|---|\n| 1 | 2 |\n[ref]: https://example.com\nAT&amp;T &lt;3 \\*x\\*";
    let got = blocks(md);
    let want = [
        (Kind::Heading(1), "Grid Tools"),
        (Kind::Paragraph, "Adds grid layers and a panel with its docs . A second line."),
        (Kind::Picture, "shot"),
        (Kind::Heading(2), "Install"),
        (Kind::Item { depth: 0, number: None }, "one"),
        (Kind::Item { depth: 1, number: None }, "two with snake_case_name"),
        (Kind::Item { depth: 0, number: Some(1) }, "first"),
        (Kind::Item { depth: 0, number: Some(2) }, "second"),
        (Kind::Item { depth: 0, number: None }, "done"),
        (Kind::Quote, "said twice"),
        (Kind::Code, "let a = 1;\n"),
        (Kind::Rule, ""),
        (Kind::Paragraph, "a  ·  b"),
        (Kind::Paragraph, "1  ·  2"),
        (Kind::Paragraph, "AT&T <3 *x*"),
    ];
    let got: Vec<(Kind, &str)> = got.iter().map(|b: &Block| (b.kind, b.text.as_str())).collect();
    assert_eq!(got, want);
    assert_eq!(inline("see <https://x.example> and <b>bold</b>"), "see https://x.example and bold");
    assert_eq!(blocks("Title\n---\nText").first().map(|b| b.kind), Some(Kind::Heading(2)));
    assert!(blocks("").is_empty());
}

/// A block's words with what each run is: `*bold*`, `/italic/`, `` `code` `` and `[link](address)`.
fn styled(block: &Block) -> String {
    let run = |r: &Run| {
        let mut text = r.text.clone();
        for (on, mark) in [(r.code, "`"), (r.italic, "/"), (r.bold, "*")] {
            if on {
                text = format!("{mark}{text}{mark}");
            }
        }
        r.link.as_ref().map_or(text.clone(), |to| format!("[{text}]({to})"))
    };
    assert_eq!(block.runs.iter().map(|r| r.text.as_str()).collect::<String>(), block.text);
    block.runs.iter().map(run).collect()
}

#[test]
fn a_readme_s_words_keep_their_styles_and_where_they_lead() {
    let cases = [
        ("Adds **grid** and *soft __both__* ones.", "Adds *grid* and /soft /*/both/* ones."),
        ("***all*** of `a *b* c`, `` a ` b ``", "*/all/* of `a *b* c`, `a ` b`"),
        ("2 * 3 * 4, a*b, snake_case_name, \\*x\\*, ~/x ~~out~~", "2 * 3 * 4, a*b, snake_case_name, *x*, ~/x out"),
        ("**bold\nover lines** then", "*bold over lines* then"),
        (
            "see [the **docs**](https://a.example/x_y_z \"t\"), _so_",
            "see [the ](https://a.example/x_y_z)[*docs*](https://a.example/x_y_z), /so/",
        ),
        (
            "[a][One] [one] [b][none] [c]\n\n[one]: <http://b.example>",
            "[a](http://b.example) [one](http://b.example) b [c]",
        ),
        (
            "at https://c.example/a_(b)_c. And <HTTPS://d.example>",
            "at [https://c.example/a_(b)_c](https://c.example/a_(b)_c). And [HTTPS://d.example](https://d.example)",
        ),
        ("[a](javascript:alert(1)) [b](file:///c:/x) [c](docs/x.md) [d](data:text/html,x)", "a b c d"),
        ("one  \ntwo\\\nthree<br>four", "one\ntwo\nthree\nfour"),
        ("a < b and c > d <b>e</b>", "a < b and c > d e"),
        ("*open **never shut", "*open **never shut"),
    ];
    for (md, want) in cases {
        let got = blocks(md);
        assert_eq!(got.len(), 1, "{md}: {got:?}");
        assert_eq!(styled(&got[0]), want, "{md}");
    }
    // lists in lists, however far in their marks stand; a heading, a quote's paragraphs and a table's
    // cells keep theirs
    let md = "# A `b`\n\n- **one**\n    - *two*\n        1. [three](https://a.example)\n    - four\n- five\n\n> **said**\n>\n> more\n\n| **a** | b |\n|---|---|";
    let got: Vec<(Kind, String)> = blocks(md).iter().map(|b| (b.kind, styled(b))).collect();
    let item = |depth, number, text: &str| (Kind::Item { depth, number }, text.to_owned());
    let want = [
        (Kind::Heading(1), "A `b`".to_owned()),
        item(0, None, "*one*"),
        item(1, None, "/two/"),
        item(2, Some(1), "[three](https://a.example)"),
        item(1, None, "four"),
        item(0, None, "five"),
        (Kind::Quote, "*said*".to_owned()),
        (Kind::Quote, "more".to_owned()),
        (Kind::Paragraph, "*a*  \u{b7}  b".to_owned()),
    ];
    assert_eq!(got, want);
    // at most a thousand links: the rest are words
    let many = blocks(&"[a](https://a.example)\n\n".repeat(1100));
    assert_eq!(many.iter().filter(|b| b.runs.iter().any(|r| r.link.is_some())).count(), 1000);
    assert_eq!(many.len(), 1100);
}

#[test]
fn only_a_web_page_s_address_opens() {
    assert_eq!(web_address("HTTP://a.example/?a=1&amp;b=2").as_deref(), Some("http://a.example/?a=1&b=2"));
    for address in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://",
        "https://a b",
        " https://a.example",
        "/x",
        "",
        "h\u{e9}",
    ] {
        assert_eq!(web_address(address), None, "{address}");
    }
}

#[test]
fn times_read_as_github_writes_them_and_say_how_long_ago_as_people_do() {
    assert_eq!(seconds_of("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(seconds_of("2000-02-29T00:00:00Z"), Some(951_782_400));
    assert_eq!(seconds_of("2023-11-14T22:13:20Z"), Some(1_700_000_000));
    assert_eq!(seconds_of("2026-13-01T00:00:00Z"), None);
    assert_eq!(seconds_of("yesterday"), None);
    let now = 1_800_000_000;
    let (minute, hour, day) = (60, 3600, 86_400);
    let cases = [
        (0, Ago::Moments),
        (44, Ago::Moments),
        (45, Ago::Minutes(1)),
        (89, Ago::Minutes(1)),
        (90, Ago::Minutes(2)),
        (44 * minute, Ago::Minutes(44)),
        (45 * minute, Ago::Hours(1)),
        (3 * hour, Ago::Hours(3)),
        (21 * hour, Ago::Hours(21)),
        (22 * hour, Ago::Days(1)),
        (36 * hour, Ago::Days(2)),
        (25 * day, Ago::Days(25)),
        (26 * day, Ago::Months(1)),
        (45 * day, Ago::Months(2)),
        (200 * day, Ago::Months(7)),
        (319 * day, Ago::Months(10)),
        (320 * day, Ago::Years(1)),
        (548 * day, Ago::Years(2)),
        (1000 * day, Ago::Years(3)),
    ];
    for (before, said) in cases {
        assert_eq!(ago(now - before, now), said, "{before} s");
    }
    // a time to come: moments
    assert_eq!(ago(now + 100, now), Ago::Moments);
}

#[test]
fn browse_keeps_the_order_it_was_last_shown_in() {
    let (store, folder) = store("sort");
    assert_eq!(store.sort(), Sort::Downloads);
    store.set_sort(Sort::Listed);
    let again = Store::new(folder.join("plugin-store"), procraft(), Sources::github(LIST_REPO));
    assert_eq!(again.sort(), Sort::Listed);
    let _ = std::fs::remove_dir_all(folder);
}

// Plugins in folders of the list's repository

const COLOURS_FILE: &str =
    "https://github.com/bearcraft-studios/procraft-plugins/releases/download/colours-1.2.0/colours.craft-plugin";

fn folder_json(id: &str, folder: &str) -> Value {
    json!({
        "id": id, "name": format!("Plugin {id}"), "author": "Bearcraft Studios", "description": "Does a thing.",
        "folder": folder, "apps": ["procraft"], "picture": "screenshots/1.png"
    })
}

fn folders_and(folders: Vec<Value>, plugins: Vec<Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({ "schema": 1, "folders": folders, "plugins": plugins })).unwrap()
}

/// `stats.json` with a folder's plugin at `version`, its file `file`.
fn counted_folder(id: &str, version: &str, url: &str, file: &[u8]) -> Vec<u8> {
    serde_json::to_vec(&json!({ "plugins": { id: {
        "downloads": 7, "latest": version, "updated": "2026-12-20T10:00:00Z", "url": url, "size": file.len(),
        "sha256": crate::digest::sha256(file), "notes": "Better.\r\nFaster."
    }}}))
    .unwrap()
}

#[test]
fn the_list_s_folders_read_beside_its_repositories_each_kept_by_its_own_rules() {
    let mut no_slug = folder_json("org.example.b", "Not a slug");
    no_slug["repo"] = json!("jane/b");
    // its author's page, and fields of an older and a newer list the app doesn't know
    let mut signed = folder_json("org.example.e", "e");
    signed["authorUrl"] = json!("https://github.com/jane-doe");
    signed["someday"] = json!({ "more": [1, 2] });
    let folders = vec![
        folder_json("org.example.a", "a"),
        no_slug,
        folder_json("org.example.c", "a"),
        folder_json("org.example.a", "d"),
        folder_json("org.example.up", ".."),
        signed,
        json!("not an entry"),
    ];
    let plugins = vec![entry_json("org.example.a", "mallory/a"), entry_json("jane.grid", "jane/grid")];
    let list = read_list(&folders_and(folders, plugins), LIST_REPO).unwrap();
    let kept: Vec<(&str, &str, Option<&str>)> =
        list.entries.iter().map(|e| (e.id.as_str(), e.repo.as_str(), e.folder.as_deref())).collect();
    assert_eq!(
        kept,
        [
            ("org.example.a", LIST_REPO, Some("a")),
            ("org.example.e", LIST_REPO, Some("e")),
            ("jane.grid", "jane/grid", None)
        ]
    );
    let why: Vec<Why> = list.skipped.iter().map(|s| s.why).collect();
    assert_eq!(why, [Why::Folder, Why::SameFolder, Why::SameId, Why::Folder, Why::NotAnEntry, Why::SameId]);
    // each author's page: a folder's as its entry says, another's of whoever its repository is under
    let pages: Vec<Option<&str>> = list.entries.iter().map(|e| e.author_url.as_deref()).collect();
    assert_eq!(pages, [None, Some("https://github.com/jane-doe"), Some("https://github.com/jane")]);
    for odd in [
        "http://github.com/jane",
        "https://github.com.example.com/jane",
        "https://github.com@example.com/jane",
        "https://github.com/",
        "https://github.com//example.com",
        "https://github.com/jane?x",
        "https://example.com/jane",
        "javascript:alert(1)",
    ] {
        let mut folder = folder_json("org.example.a", "a");
        folder["authorUrl"] = json!(odd);
        let list = read_list(&folders_and(vec![folder], Vec::new()), LIST_REPO).unwrap();
        assert_eq!((list.entries.len(), &list.entries[0].author_url), (1, &None), "{odd}");
    }
    assert_eq!(list.entry_of_folder("e").map(|e| e.id.as_str()), Some("org.example.e"));
    assert_eq!(list.entry_of_repo(LIST_REPO), None);
    assert_eq!(list.entries[0].home().web(), format!("https://github.com/{LIST_REPO}/tree/HEAD/plugins/a"));
    // folders that aren't a list leave the rest; without any the list reads as it always did
    let odd = serde_json::to_vec(&json!({ "folders": "x", "plugins": [entry_json("jane.a", "jane/a")] })).unwrap();
    assert_eq!(read_list(&odd, LIST_REPO).unwrap().entries.len(), 1);
}

#[test]
fn a_folder_s_plugin_installs_and_updates_from_the_downloads_file_without_asking_the_api() {
    let (store, folder) = store("folder");
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    let file = b"a plugin file".to_vec();
    let id = "org.example.colours";
    net.answer(LIST, 200, &[], &folders_and(vec![folder_json(id, "colours")], Vec::new()));
    net.answer(STATS, 200, &[("ETag", "\"s1\"")], &counted_folder(id, "1.2.0", COLOURS_FILE, &file));
    net.answer(COLOURS_FILE, 302, &[("Location", "https://release-assets.githubusercontent.com/c")], b"");
    net.answer("https://release-assets.githubusercontent.com/c", 200, &[], &file);
    let catalogue = store.refresh(10, true, &fetch).catalogue.unwrap();
    let entry = catalogue.registry.entry(id).unwrap();
    let release = catalogue.folder_release(entry).unwrap();
    assert_eq!((release.version.as_str(), release.notes.as_str()), ("1.2.0", "Better.\nFaster."));
    // it comes with the app, an older version: listed, installed, with its update
    for apps_own in [true, false] {
        let installed = [Installed { id: id.to_owned(), version: "1.1.0".to_owned(), apps_own }];
        let cards = store.listings(&catalogue, &installed, &Browse::default());
        assert_eq!(cards.len(), 1);
        assert!(cards[0].update && cards[0].installed.as_deref() == Some("1.1.0") && cards[0].downloads == 7);
        let found = store.check_updates(Some(&catalogue), &installed, 20, 1, &fetch);
        assert_eq!(found.iter().map(|u| u.latest.as_str()).collect::<Vec<_>>(), ["1.2.0"]);
        assert_eq!(store.kept_updates(Some(&catalogue), &installed), found);
    }
    let newest = [Installed { id: id.to_owned(), version: "1.2.0".to_owned(), apps_own: true }];
    assert!(store.kept_updates(Some(&catalogue), &newest).is_empty());
    // its file: the downloads file asked again (unchanged), then the file, held to what that says
    net.forget_asked();
    let source = Source::Folder { id: id.to_owned(), folder: "colours".to_owned() };
    let got = store.download(&source, Some(id), true, 30, &fetch).unwrap();
    assert_eq!(got.bytes, file);
    let origin = got.origin.clone();
    assert_eq!((origin.repo.as_deref(), origin.folder.as_deref()), (Some(LIST_REPO), Some("colours")));
    assert_eq!((origin.version.as_deref(), origin.listed), (Some("1.2.0"), true));
    assert!(net.asked().iter().all(|r| !r.url.starts_with(API)), "{:?}", net.asked());
    // noted with its folder, its updates still come from there, though the list no longer has it
    store.installed(id, got.origin);
    assert_eq!(store.origin(id), Some(origin));
    let old = [Installed { id: id.to_owned(), version: "1.1.0".to_owned(), apps_own: false }];
    let unlisted = Catalogue { registry: Registry::default(), ..catalogue.clone() };
    assert_eq!(store.kept_updates(Some(&unlisted), &old).len(), 1);
    // another file than the downloads file says; a file of another repository; none; one sent away
    let other = "https://github.com/mallory/x/releases/download/colours-1.2.0/colours.craft-plugin";
    let elsewhere = "https://release-assets.githubusercontent.com/c";
    net.answer(elsewhere, 200, &[], b"A plugin file");
    assert_eq!(store.download(&source, None, true, 40, &fetch), Err(Problem::Digest));
    net.answer(elsewhere, 200, &[], b"a plugin");
    assert_eq!(store.download(&source, None, true, 50, &fetch), Err(Problem::Size));
    net.answer(COLOURS_FILE, 302, &[("Location", "https://cdn.example.com/c")], b"");
    net.answer("https://cdn.example.com/c", 200, &[], &file);
    assert_eq!(store.download(&source, None, false, 60, &fetch), Err(Problem::Redirected));
    net.answer(STATS, 200, &[("ETag", "\"s2\"")], &counted_folder(id, "1.2.0", other, &file));
    net.answer(other, 200, &[], &file);
    assert_eq!(store.download(&source, None, true, 70, &fetch), Err(Problem::NoPluginFile));
    net.answer(STATS, 200, &[("ETag", "\"s3\"")], br#"{"plugins": {}}"#);
    assert_eq!(store.download(&source, None, true, 80, &fetch), Err(Problem::NoPluginFile));
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_folder_s_file_needs_its_address_size_and_sha256() {
    let whole = || {
        let read: Value = serde_json::from_slice(&counted_folder("a.b", "1.0.0", COLOURS_FILE, b"f")).unwrap();
        read
    };
    let asset = |v: &Value| read_stats(&serde_json::to_vec(v).unwrap()).plugins["a.b"].asset.clone();
    assert_eq!(asset(&whole()).map(|a| a.name), Some("colours.craft-plugin".to_owned()));
    for (key, value) in [
        ("url", json!("http://github.com/x/y/releases/download/1/y.craft-plugin")),
        ("url", json!("https://github.com/x/y/releases/download/1/y.zip")),
        ("url", json!(7)),
        ("size", json!(0)),
        ("size", json!("12")),
        ("sha256", json!("abc")),
        ("sha256", Value::Null),
    ] {
        let mut odd = whole();
        odd["plugins"]["a.b"][key] = value.clone();
        assert_eq!(asset(&odd), None, "{key} {value}");
        // the rest of the row still reads
        assert_eq!(read_stats(&serde_json::to_vec(&odd).unwrap()).plugins["a.b"].latest.as_deref(), Some("1.0.0"));
    }
}

#[test]
fn a_github_address_of_a_folder_of_the_list_s_repository_is_that_folder() {
    let at = |text: &str| folder_of(text, LIST_REPO);
    let colours = Some("colours".to_owned());
    assert_eq!(at(&format!("https://github.com/{LIST_REPO}/tree/main/plugins/colours")), colours);
    assert_eq!(at(&format!(" github.com/{LIST_REPO}/blob/HEAD/plugins/colours/README.md?plain=1")), colours);
    assert_eq!(at("https://github.com/Bearcraft-Studios/ProCraft-Plugins/tree/main/plugins/colours#x"), colours);
    assert_eq!(at("https://github.com/jane/x/tree/main/plugins/colours"), None);
    assert_eq!(at(&format!("https://github.com/{LIST_REPO}/tree/main/tools/colours")), None);
    assert_eq!(at(&format!("https://github.com/{LIST_REPO}")), None);
    assert_eq!(at("bearcraft-studios/procraft-plugins"), None);
}

// Pictures

/// A PNG's first bytes, of `width` by `height` (its picture left out: only its header is read here).
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0DIHDR".to_vec();
    b.extend(width.to_be_bytes());
    b.extend(height.to_be_bytes());
    b
}

#[test]
fn a_picture_is_only_ever_a_file_of_the_plugin_s_own() {
    let own = Home::of_repo("jane/grid");
    let folder = Home { repo: LIST_REPO.to_owned(), folder: Some("colours".to_owned()) };
    let at = |home: &Home, written: &str| pictures::address(home, written);
    let some = |s: &str| Some(s.to_owned());
    for (written, want) in [
        ("shot.png", "jane/grid/HEAD/shot.png"),
        ("./docs/../shots/a%20b.JPeG", "jane/grid/HEAD/shots/a%20b.JPeG"),
        ("/shots/é.webp?raw=true#x", "jane/grid/HEAD/shots/%C3%A9.webp"),
        ("https://raw.githubusercontent.com/Jane/Grid/main/a.jpg", "jane/grid/main/a.jpg"),
        ("https://raw.githubusercontent.com/jane/grid/refs/heads/main/a.jpg", "jane/grid/refs/heads/main/a.jpg"),
    ] {
        assert_eq!(at(&own, written), some(want), "{written}");
        assert!(pictures::is_address(want), "{want}");
    }
    let inside = "bearcraft-studios/procraft-plugins/HEAD/plugins/colours/screenshots/1.png";
    for written in ["screenshots/1.png", "../colours/screenshots/1.png", "/plugins/colours/screenshots/1.png"] {
        assert_eq!(at(&folder, written), some(inside), "{written}");
    }
    // another host or repository, another kind of address or of file, out of the plugin's place
    for written in [
        "",
        "shot.svg",
        "shot.gif",
        ".png",
        "http://raw.githubusercontent.com/jane/grid/main/a.png",
        "https://raw.githubusercontent.com/mallory/grid/main/a.png",
        "https://raw.githubusercontent.com/jane/grid/../../mallory/x/main/a.png",
        "https://raw.githubusercontent.com/jane/grid/main/../../../mallory/x/main/a.png",
        "https://raw.githubusercontent.com/jane/grid/a.png",
        "https://raw.githubusercontent.com.example.com/jane/grid/main/a.png",
        "https://raw.githubusercontent.com@example.com/jane/grid/main/a.png",
        "https://github.com/jane/grid/raw/main/a.png",
        "https://example.com/a.png",
        "//example.com/a.png",
        "javascript:a.png",
        "file:///a.png",
        "data:image/png;base64,AAAA.png",
        "C:\\a.png",
        "..\\a.png",
        "../a.png",
        "a/../../a.png",
        "%2e%2e/a.png",
        "a/%2e%2e/%2E%2E/a.png",
        "..%2Fa.png",
        "a%00.png",
        "a%ZZ.png",
        "a%.png",
        "a\n.png",
        "a//b.png",
    ] {
        assert_eq!(at(&own, written), None, "{written}");
    }
    for written in [
        "../kit/shot.png",
        "../../shot.png",
        "/shot.png",
        "/plugins/colours.png",
        "/plugins/colours-2/shot.png",
        "https://raw.githubusercontent.com/bearcraft-studios/procraft-plugins/main/plugins/kit/shot.png",
        "screenshots/%2e%2e/%2e%2e/kit/shot.png",
    ] {
        assert_eq!(at(&folder, written), None, "{written}");
    }
    assert_eq!(at(&own, &format!("{}.png", "a".repeat(2000))), None);
    assert_eq!(at(&own, &format!("{}a.png", "a/".repeat(40))), None);
    for odd in ["jane/grid/HEAD/a.svg", "jane/grid/HEAD/../a.png", "jane/grid", "", "a b/c/HEAD/a.png"] {
        assert!(!pictures::is_address(odd), "{odd}");
    }
}

#[test]
fn a_picture_is_a_png_jpeg_or_webp_of_a_size_that_may_show() {
    let size = |b: &[u8]| pictures::Picture::read(b.to_vec()).map(|p| (p.width, p.height));
    assert_eq!(size(&png(1600, 1000)), Ok((1600, 1000)));
    assert_eq!(size(&png(4096, 4096)), Ok((4096, 4096)));
    assert_eq!(size(&png(4097, 10)), Err(Problem::TooBig));
    assert_eq!(size(&png(10, u32::MAX)), Err(Problem::TooBig));
    assert_eq!(size(&png(0, 10)), Err(Problem::Unreadable));
    // a JPEG: an application segment and a table before its frame
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xC4, 0, 3, 9, 0xFF, 0xFF, 0xC2, 0, 11, 8];
    jpeg.extend([0x03, 0xE8, 0x06, 0x40, 3]);
    assert_eq!(size(&jpeg), Ok((1600, 1000)));
    // one that goes round nowhere, or straight to its picture
    assert_eq!(size(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0xFF, 0xE0]), Err(Problem::Unreadable));
    assert_eq!(size(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 4, 1, 2]), Err(Problem::Unreadable));
    let webp = |kind: &[u8], rest: &[u8]| [b"RIFF\0\0\0\0WEBP", kind, b"\0\0\0\0", rest].concat();
    assert_eq!(size(&webp(b"VP8X", &[0, 0, 0, 0, 0x3F, 0x06, 0, 0xE7, 0x03, 0])), Ok((1600, 1000)));
    assert_eq!(size(&webp(b"VP8L", &[0x2F, 0x3F, 0xC6, 0xF9, 0])), Ok((1600, 1000)));
    assert_eq!(size(&webp(b"VP8 ", &[0, 0, 0, 0x9D, 0x01, 0x2A, 0x40, 0x06, 0xE8, 0x03])), Ok((1600, 1000)));
    assert_eq!(size(&webp(b"VP8X", &[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0, 0, 0])), Err(Problem::TooBig));
    // anything else, and each cut short anywhere
    for odd in [&b"<svg xmlns='x'/>"[..], b"GIF89a\x10\0\x10\0", b"<!DOCTYPE html>", b"", b"RIFF\0\0\0\0WAVE"] {
        assert_eq!(size(odd), Err(Problem::Unreadable));
    }
    for whole in [png(16, 16), jpeg, webp(b"VP8X", &[0, 0, 0, 0, 1, 0, 0, 1, 0, 0]), webp(b"VP8L", &[0x2F, 1, 1, 1, 1])]
    {
        for cut in 0..whole.len() {
            let _ = size(&whole[..cut]);
        }
    }
    let mut heavy = png(16, 16);
    heavy.resize(pictures::MOST_PICTURE + 1, 0);
    assert_eq!(size(&heavy), Err(Problem::TooBig));
    heavy.pop();
    assert_eq!(size(&heavy), Ok((16, 16)));
}

#[test]
fn a_picture_is_kept_asked_for_again_after_a_day_and_shown_offline() {
    let (store, folder) = store("pictures");
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    let shot = "jane/grid/HEAD/shot.png";
    let url = format!("{RAW}/{shot}");
    net.answer(&url, 200, &[("ETag", "\"p1\"")], &png(16, 9));
    assert_eq!(store.kept_picture(shot), None);
    let day = pictures::PICTURE_AGE;
    let got = store.picture(shot, day, &fetch).unwrap();
    assert_eq!((got.width, got.height), (16, 9));
    assert_eq!(store.kept_picture(shot).as_ref(), Some(&got));
    // within the day nothing is asked; after it, with its ETag, and unchanged it is as kept
    net.forget_asked();
    assert_eq!(store.picture(shot, day * 2 - 1, &fetch).as_ref(), Ok(&got));
    assert!(net.asked().is_empty());
    assert_eq!(store.picture(shot, day * 2, &fetch).as_ref(), Ok(&got));
    assert!(net.asked()[0].headers.contains(&("If-None-Match".to_owned(), "\"p1\"".to_owned())));
    assert_eq!(store.picture(shot, day * 3 - 1, &fetch).as_ref(), Ok(&got));
    assert_eq!(net.asked().len(), 1);
    // something else in its place, or no network: the good copy stays
    net.answer(&url, 200, &[("ETag", "\"p2\"")], b"<html>");
    assert_eq!(store.picture(shot, day * 4, &fetch).as_ref(), Ok(&got));
    *net.down.lock().unwrap() = true;
    assert_eq!(store.picture(shot, day * 5, &fetch).as_ref(), Ok(&got));
    *net.down.lock().unwrap() = false;
    // never kept: not a picture, sent to another host, an address that isn't a picture's
    let at = |name: &str| format!("jane/grid/HEAD/{name}");
    net.answer(&format!("{RAW}/{}", at("html.png")), 200, &[], b"<html>");
    assert_eq!(store.picture(&at("html.png"), 1, &fetch), Err(Problem::Unreadable));
    net.answer(&format!("{RAW}/{}", at("away.png")), 302, &[("Location", "https://example.com/a.png")], b"");
    net.answer("https://example.com/a.png", 200, &[], &png(1, 1));
    assert_eq!(store.picture(&at("away.png"), 1, &fetch), Err(Problem::Redirected));
    net.forget_asked();
    for odd in ["jane/grid/HEAD/../../x.png", "https://example.com/a.png", "jane/grid/HEAD/state.json", ""] {
        assert_eq!(store.picture(odd, 1, &fetch), Err(Problem::NotAnAddress), "{odd}");
    }
    assert!(net.asked().is_empty());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn the_pictures_kept_stay_under_their_most_the_ones_read_longest_ago_going_first() {
    let (store, folder) = store("pictures-most");
    let net = Net::default();
    let fetch = |r: Request| net.fetch(r);
    let mut full = png(16, 16);
    full.resize(pictures::MOST_PICTURE, 0);
    let fit = pictures::MOST_KEPT / pictures::MOST_PICTURE as u64;
    let at = |n: u64| format!("jane/grid/HEAD/{n}.png");
    for n in 0..fit + 2 {
        net.answer(&format!("{RAW}/{}", at(n)), 200, &[], &full);
        assert!(store.picture(&at(n), 100 + n, &fetch).is_ok());
    }
    let kept = |n: u64| store.kept_picture(&at(n)).is_some();
    assert!(!kept(0) && !kept(1) && kept(2) && kept(fit + 1));
    let files = std::fs::read_dir(folder.join("plugin-store").join(PICTURES)).unwrap().count() as u64;
    assert_eq!(files, fit);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_page_s_pictures_stand_where_they_are_written_at_most_ten_of_them() {
    let home = Home { repo: LIST_REPO.to_owned(), folder: Some("colours".to_owned()) };
    let md = "# Colours\n\n![The wheel](screenshots/1.png \"a title\")\n![ ](screenshots/2.png)\n*The wheel.*\n\n\
        Open it ![here](<screenshots/a b.png>) and draw.\nThen\n![badge](https://img.shields.io/x.png)\nstop.\n\n\
        - one ![in a list](screenshots/3.png)\n\n| ![a](screenshots/4.png) | words |\n\
        [![linked **bold**](screenshots/5.png)](https://example.com)\n\n![by name][shot]\n\n```\n![code](screenshots/6.png)\n```";
    let got: Vec<(Kind, String, String)> =
        readme::page(md, &home).into_iter().map(|b| (b.kind, b.text, b.picture)).collect();
    let at = |name: &str| format!("{LIST_REPO}/HEAD/plugins/colours/screenshots/{name}");
    let words = |kind: Kind, text: &str| (kind, text.to_owned(), String::new());
    let picture = |text: &str, name: &str| (Kind::Picture, text.to_owned(), at(name));
    let want = [
        words(Kind::Heading(1), "Colours"),
        picture("The wheel", "1.png"),
        picture("", "2.png"),
        words(Kind::Paragraph, "The wheel."),
        words(Kind::Paragraph, "Open it and draw. Then"),
        picture("here", "a%20b.png"),
        words(Kind::Paragraph, "stop."),
        words(Kind::Item { depth: 0, number: None }, "one"),
        picture("in a list", "3.png"),
        words(Kind::Paragraph, "words"),
        picture("a", "4.png"),
        picture("linked bold", "5.png"),
        words(Kind::Code, "![code](screenshots/6.png)"),
    ];
    assert_eq!(got, want);
    let many: String = (0..30).map(|n| format!("![{n}](screenshots/{n}.png)\n")).collect();
    let shown = readme::page(&many, &home);
    assert_eq!(shown.len(), pictures::MOST_PICTURES);
    assert_eq!(shown.last().map(|b| b.text.as_str()), Some("9"));
}

#[test]
fn a_readme_of_brackets_alone_reads_at_once() {
    let started = std::time::Instant::now();
    for piece in ["[", "![", "[(", "<", "[]", "![](", "(", "&", "*_", "*a ", "_a* ", "`", "``` `", "h", "https://a "] {
        let _ = blocks(&piece.repeat(MOST_README / piece.len()));
    }
    let half = MOST_README / 2;
    let deep = blocks(&format!("{}x{}", "[".repeat(half), "]".repeat(half)));
    assert_eq!(deep.len(), 1);
    // (a debug build reads each in well under a second; before, one line took minutes)
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

#[test]
fn where_plugins_came_from_isnt_written_over_while_it_cant_be_read() {
    let (store, folder) = store("unread-notes");
    let origin = Origin { repo: Some("jane/a".into()), ..Origin::default() };
    store.change_state(|s| {
        s.origins.insert("jane.a".into(), origin.clone());
    });
    let path = folder.join("plugin-store").join(STATE);
    if let Some(_shut) = crate::kept::Unreadable::new(&path) {
        store.change_state(|s| s.list = Read { at: 5, etag: None });
    }
    assert_eq!(store.read_state().origins.get("jane.a"), Some(&origin));
    store.change_state(|s| s.list = Read { at: 6, etag: None });
    assert_eq!((store.read_state().list.at, store.read_state().origins.len()), (6, 1));
    // damaged: put aside, and the store goes on
    std::fs::write(&path, b"{\"origins\":").unwrap();
    store.change_state(|s| s.list = Read { at: 7, etag: None });
    assert_eq!(store.read_state().list.at, 7);
    assert_eq!(std::fs::read(path.with_file_name("state.json.damaged")).unwrap(), b"{\"origins\":");
    let _ = std::fs::remove_dir_all(folder);
}
