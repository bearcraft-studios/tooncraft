//! The network as a permission: asked on a plugin's first request, kept with it, and only the
//! domains its manifest names.

use super::*;

struct Files;

impl Storage for Files {}

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("craft-network-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_request_is_made_only_once_the_person_let_the_plugin_and_the_first_one_asks() {
    let store = dir("grant");
    let id = "jane.weather";
    assert_eq!(Grant::read(&store, id), Grant::default());
    // the first request asks (kept, so its card shows the switch from now on); the next, still
    // unanswered, is off
    let url = "https://api.example.com/today";
    assert_eq!(check(&Files, &store, id, &[], url), Check::Asking);
    assert_eq!(Grant::read(&store, id), Grant { asked: true, allowed: false });
    assert_eq!(check(&Files, &store, id, &[], url), Check::Off);
    assert_eq!(Check::Off.error().map(|e| e.code), Some("not_allowed"));
    // let, it goes; turned off again, it doesn't
    assert_eq!(set(&Files, &store, id, true).unwrap(), json!({ "type": "network", "allowed": true }));
    assert_eq!(check(&Files, &store, id, &[], url), Check::Go);
    assert_eq!(Check::Go.error(), None);
    set(&Files, &store, id, false).unwrap();
    assert_eq!(check(&Files, &store, id, &[], url), Check::Off);
    // another plugin's choice is its own
    assert_eq!(check(&Files, &store, "jane.other", &[], url), Check::Asking);
    // a file that doesn't read is nothing chosen
    std::fs::write(store.join(id).join(GRANT_FILE), b"{not json").unwrap();
    assert_eq!(Grant::read(&store, id), Grant::default());
    let _ = std::fs::remove_dir_all(&store);
}

#[test]
fn only_the_domains_a_manifest_names_are_reached_whatever_the_address_hides() {
    let store = dir("domains");
    let id = "jane.weather";
    set(&Files, &store, id, true).unwrap();
    let domains = vec!["api.example.com".to_owned(), "*.example.org".to_owned()];
    let go = |url: &str| check(&Files, &store, id, &domains, url);
    assert_eq!(go("https://api.example.com/x"), Check::Go);
    assert_eq!(go("HTTPS://API.Example.COM:443/x?y#z"), Check::Go);
    assert_eq!(go("https://api.example.com./x"), Check::Go);
    assert_eq!(go("http://example.org"), Check::Go);
    assert_eq!(go("https://a.b.example.org/x"), Check::Go);
    // a name that only ends the same, another under the plain domain, a user before an @
    assert_eq!(go("https://badexample.org/"), Check::Outside("badexample.org".into()));
    assert_eq!(go("https://www.api.example.com/"), Check::Outside("www.api.example.com".into()));
    assert_eq!(go("https://api.example.com@evil.test/"), Check::Outside("evil.test".into()));
    assert_eq!(go("https://evil.test\\@api.example.com/"), Check::Outside("evil.test".into()));
    // a host written with escapes or other signs is read by the platform as some other host
    assert_eq!(go("https://evil.test%2f.example.org/"), Check::Outside("evil.test%2f.example.org".into()));
    assert_eq!(go("https://evil.test%2eexample.org/"), Check::Outside("evil.test%2eexample.org".into()));
    assert_eq!(go("https://evil.test/?api.example.com"), Check::Outside("evil.test".into()));
    assert_eq!(go("ftp://api.example.com/"), Check::Outside(String::new()));
    assert!(go("https://evil.test/").error().is_some_and(|e| e.message.contains("evil.test")));
    // naming none, every host is reached
    assert_eq!(check(&Files, &store, id, &[], "https://anything.test/"), Check::Go);
    // an address outside never asks
    assert_eq!(check(&Files, &store, "jane.new", &domains, "https://evil.test/"), Check::Outside("evil.test".into()));
    assert_eq!(Grant::read(&store, "jane.new"), Grant::default());
    let _ = std::fs::remove_dir_all(&store);
}

#[test]
fn hosts_and_domains_read_as_written() {
    assert_eq!(host_of("https://[::1]:8080/x").as_deref(), Some("::1"));
    assert_eq!(host_of("http://a").as_deref(), Some("a"));
    assert_eq!(host_of("https://"), None);
    assert_eq!(host_of("https://user:pw@Host.test:1/"), Some("host.test".into()));
    for good in ["example.com", "*.example.com", "a-b.c1.test", "localhost"] {
        assert!(valid_domain(good), "{good}");
    }
    for bad in ["", "*.", "Example.com", "a..b", "-a.b", "a-.b", "a/b", "*example.com", "a.*.b", "a b", "a.b:80"] {
        assert!(!valid_domain(bad), "{bad}");
    }
    assert_eq!(label(&[]), "Network");
    let domains: Vec<String> = ["a.test", "b.test", "c.test", "d.test", "e.test"].map(String::from).to_vec();
    assert_eq!(label(&domains[..2]), "Network: a.test, b.test");
    assert_eq!(label(&domains), "Network: a.test, b.test, c.test and 2 more");
}

#[test]
fn a_redirect_s_address_reads_from_the_one_it_answered() {
    let base = "https://a.test/one/two/three?x=1#top";
    let to = |location: &str| resolve(base, location);
    assert_eq!(to("https://b.test/x").as_deref(), Some("https://b.test/x"));
    assert_eq!(to("  HTTP://b.test/x ").as_deref(), Some("HTTP://b.test/x"));
    assert_eq!(to("//b.test/x").as_deref(), Some("https://b.test/x"));
    assert_eq!(to("/x/./y/../z?q#f").as_deref(), Some("https://a.test/x/z?q#f"));
    assert_eq!(to("four").as_deref(), Some("https://a.test/one/two/four"));
    assert_eq!(to("../four/").as_deref(), Some("https://a.test/one/four/"));
    assert_eq!(to("../../../../four").as_deref(), Some("https://a.test/four"));
    assert_eq!(to("..").as_deref(), Some("https://a.test/one/"));
    assert_eq!(to("?y=2").as_deref(), Some("https://a.test/one/two/three?y=2"));
    assert_eq!(to("#end").as_deref(), Some("https://a.test/one/two/three?x=1#end"));
    assert_eq!(to("").as_deref(), Some("https://a.test/one/two/three?x=1"));
    assert_eq!(resolve("https://a.test", "x").as_deref(), Some("https://a.test/x"));
    assert_eq!(resolve("http://u@a.test:8/", "/x").as_deref(), Some("http://u@a.test:8/x"));
    // anywhere but http or https leads nowhere
    for elsewhere in ["ftp://b.test/", "file:///etc/passwd", "javascript:alert(1)", "data:text/plain,hi"] {
        assert_eq!(to(elsewhere), None, "{elsewhere}");
    }
    // a colon later on is a path's
    assert_eq!(to("/x:y").as_deref(), Some("https://a.test/x:y"));
    assert_eq!(to("x/y:z").as_deref(), Some("https://a.test/one/two/x/y:z"));
}

/// The requests a server of the tests was made.
type Made = std::rc::Rc<std::cell::RefCell<Vec<Request>>>;

/// A server of the tests: each address answered as `answers` says (a status and a `Location`,
/// or 200), every request kept.
fn server(answers: &[(&str, u16, &str)]) -> (impl FnMut(Request) -> Response + use<>, Made) {
    let made = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let kept = std::rc::Rc::clone(&made);
    let answers: Vec<(String, u16, String)> =
        answers.iter().map(|(u, s, l)| ((*u).to_owned(), *s, (*l).to_owned())).collect();
    let fetch = move |request: Request| {
        kept.borrow_mut().push(request.clone());
        match answers.iter().find(|(url, ..)| *url == request.url) {
            Some((_, status, location)) => Response {
                status: *status,
                headers: vec![("Location".to_owned(), location.clone())],
                body: b"moved".to_vec(),
                error: None,
            },
            None => Response { status: 200, headers: Vec::new(), body: b"here".to_vec(), error: None },
        }
    };
    (fetch, made)
}

fn asking(method: &str, url: &str) -> Request {
    Request {
        method: method.to_owned(),
        url: url.to_owned(),
        headers: vec![
            ("Authorization".to_owned(), "Bearer secret".to_owned()),
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("X-Mine".to_owned(), "kept".to_owned()),
        ],
        body: b"{}".to_vec(),
    }
}

fn names(request: &Request) -> Vec<&str> {
    request.headers.iter().map(|(name, _)| name.as_str()).collect()
}

#[test]
fn redirects_are_followed_only_within_the_domains_a_manifest_names() {
    let domains = vec!["api.example.com".to_owned(), "*.example.org".to_owned()];
    // within them: followed, relative addresses too, the answer and the address it came from
    let (fetch, made) = server(&[
        ("https://api.example.com/a", 301, "/b"),
        ("https://api.example.com/b", 302, "https://cdn.example.org/c"),
    ]);
    let followed = follow(&domains, asking("GET", "https://api.example.com/a"), fetch);
    assert_eq!(followed.url, "https://cdn.example.org/c");
    assert_eq!((followed.response.status, followed.response.error.as_deref()), (200, None));
    assert_eq!(followed.response.body, b"here");
    let urls: Vec<String> = made.borrow().iter().map(|r| r.url.clone()).collect();
    assert_eq!(urls, ["https://api.example.com/a", "https://api.example.com/b", "https://cdn.example.org/c"]);
    // to another host: never made, the redirect's answer comes back with why
    for elsewhere in [
        "https://evil.test/steal",
        "//evil.test/",
        "https://api.example.com@evil.test/",
        "https://evil.test%2eexample.org/",
    ] {
        let (fetch, made) = server(&[("https://api.example.com/a", 307, elsewhere)]);
        let followed = follow(&domains, asking("GET", "https://api.example.com/a"), fetch);
        assert_eq!(made.borrow().len(), 1, "{elsewhere} never asked");
        assert_eq!(followed.url, "https://api.example.com/a");
        assert_eq!((followed.response.status, followed.response.body.as_slice()), (307, b"moved".as_slice()));
        let error = followed.response.error.unwrap_or_default();
        assert!(error.contains("isn't one of the domains"), "{elsewhere}: {error}");
    }
    // nor anywhere but http or https
    let (fetch, made) = server(&[("https://api.example.com/a", 302, "file:///etc/passwd")]);
    let followed = follow(&domains, asking("GET", "https://api.example.com/a"), fetch);
    assert_eq!(made.borrow().len(), 1);
    assert!(followed.response.error.is_some_and(|e| e.contains("isn't http or https")));
    // naming none, any http or https address is followed
    let (fetch, made) = server(&[("https://a.test/", 302, "http://b.test/")]);
    assert_eq!(follow(&[], asking("GET", "https://a.test/"), fetch).url, "http://b.test/");
    assert_eq!(made.borrow().len(), 2);
}

#[test]
fn a_redirect_turns_a_post_into_a_get_as_the_web_does_and_keeps_credentials_to_their_origin() {
    // a 303 (and a 301 or 302 answering a POST): a GET without the body or its headers
    for status in [301, 302, 303] {
        let (fetch, made) = server(&[("https://a.test/post", status, "/done")]);
        follow(&[], asking("POST", "https://a.test/post"), fetch);
        let next = made.borrow()[1].clone();
        assert_eq!((next.method.as_str(), next.body.len()), ("GET", 0), "{status}");
        assert_eq!(names(&next), ["Authorization", "X-Mine"], "{status}: same origin, credentials kept");
    }
    // a 307 or 308: as it was
    for status in [307, 308] {
        let (fetch, made) = server(&[("https://a.test/post", status, "/again")]);
        follow(&[], asking("PUT", "https://a.test/post"), fetch);
        let next = made.borrow()[1].clone();
        assert_eq!((next.method.as_str(), next.body.as_slice()), ("PUT", b"{}".as_slice()));
        assert_eq!(names(&next), ["Authorization", "Content-Type", "X-Mine"]);
    }
    // a 301 or 302 answering anything but a POST keeps its method; a 303 keeps a HEAD
    let (fetch, made) = server(&[("https://a.test/x", 302, "/y")]);
    follow(&[], asking("PUT", "https://a.test/x"), fetch);
    assert_eq!(made.borrow()[1].method, "PUT");
    let (fetch, made) = server(&[("https://a.test/x", 303, "/y")]);
    follow(&[], asking("HEAD", "https://a.test/x"), fetch);
    assert_eq!(made.borrow()[1].method, "HEAD");
    // to another origin (host, scheme or port): the credentials stay behind
    for elsewhere in ["https://b.test/", "http://a.test/", "https://a.test:8443/"] {
        let (fetch, made) = server(&[("https://a.test/x", 307, elsewhere)]);
        follow(&[], asking("GET", "https://a.test/x"), fetch);
        assert_eq!(names(&made.borrow()[1]), ["Content-Type", "X-Mine"], "{elsewhere}");
    }
}

#[test]
fn a_redirect_without_a_location_or_one_round_and_round_ends() {
    // no `Location`, or a status that isn't a redirect to follow: the answer as it came
    let mut fetch = |_: Request| Response { status: 302, ..Response::default() };
    let followed = follow(&[], asking("GET", "https://a.test/"), &mut fetch);
    assert_eq!((followed.response.status, followed.response.error), (302, None));
    let (fetch, made) = server(&[("https://a.test/", 300, "/other"), ("https://a.test/n", 304, "/other")]);
    assert_eq!(follow(&[], asking("GET", "https://a.test/"), fetch).response.status, 300);
    assert_eq!(made.borrow().len(), 1);
    // round and round: given up after the most redirects
    let (fetch, made) = server(&[("https://a.test/a", 302, "/b"), ("https://a.test/b", 302, "/a")]);
    let followed = follow(&[], asking("GET", "https://a.test/a"), fetch);
    assert_eq!(made.borrow().len(), MOST_REDIRECTS + 1);
    assert_eq!(followed.response.status, 302);
    assert!(followed.response.error.is_some_and(|e| e.contains("more than 10")));
    // an address too long isn't followed
    let long = format!("/{}", "x".repeat(LONGEST_URL));
    let (fetch, made) = server(&[("https://a.test/a", 302, long.as_str())]);
    assert!(follow(&[], asking("GET", "https://a.test/a"), fetch).response.error.is_some());
    assert_eq!(made.borrow().len(), 1);
}

#[test]
fn what_the_person_chose_isnt_written_over_while_it_cant_be_read() {
    let store = dir("unread");
    let (id, url) = ("jane.weather", "https://api.example.com/today");
    set(&Files, &store, id, true).unwrap();
    if let Some(_shut) = crate::kept::Unreadable::new(&store.join(id).join(GRANT_FILE)) {
        assert_eq!(check(&Files, &store, id, &[], url), Check::Off, "not made, and not asked anew");
    }
    assert_eq!(Grant::read(&store, id), Grant { asked: true, allowed: true });
    assert_eq!(check(&Files, &store, id, &[], url), Check::Go);
    // a damaged one is nothing chosen, and stays beside the new one
    std::fs::write(store.join(id).join(GRANT_FILE), b"{\"allowed\":tr").unwrap();
    assert_eq!(check(&Files, &store, id, &[], url), Check::Asking);
    assert_eq!(std::fs::read(store.join(id).join("network.json.damaged")).unwrap(), b"{\"allowed\":tr");
    let _ = std::fs::remove_dir_all(store);
}
