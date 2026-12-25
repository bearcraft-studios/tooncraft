//! The network as a permission: a plugin's `http.request` reaches the network only once the person
//! let it (each app shows a switch for it on the plugin's card, from its first request on), and
//! only the domains its manifest names, if it names any (`"network": ["api.example.com",
//! "*.example.org"]`). What the person chose is kept in the plugin's own folder ([`GRANT_FILE`]).
//! Redirects are followed here, not by the platform ([`follow`]), each address checked the same.

use std::path::Path;

use serde_json::{Value, json};

use crate::app::{ApiError, Request, Response, Storage};

/// The file what the person chose for a plugin is kept in, in its own folder.
pub const GRANT_FILE: &str = "network.json";

/// The most bytes of it.
const MOST_GRANT: usize = 1 << 16;

/// The most domains a manifest names.
pub const MOST_DOMAINS: usize = 32;

/// What the person chose about a plugin reaching the network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grant {
    /// It asked (made a request) or the person chose: its card shows the switch.
    pub asked: bool,
    /// The person let it.
    pub allowed: bool,
}

impl Grant {
    /// Plugin `id`'s, as kept under `store` (not asked, not let, if nothing is kept or it doesn't
    /// read).
    pub fn read(store: &Path, id: &str) -> Grant {
        let text = std::fs::read_to_string(store.join(id).join(GRANT_FILE)).unwrap_or_default();
        Grant::of(&serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    /// The same, to be written again: an error if it is there and can't be read, so what the person
    /// chose isn't written over (see [`crate::kept`]).
    pub fn to_change(store: &Path, id: &str) -> std::io::Result<Grant> {
        crate::kept::to_change(&store.join(id).join(GRANT_FILE), MOST_GRANT).map(|value| Grant::of(&value))
    }

    fn of(value: &Value) -> Grant {
        let allowed = value.get("allowed").and_then(Value::as_bool).unwrap_or(false);
        let asked = allowed || value.get("asked").and_then(Value::as_bool).unwrap_or(false);
        Grant { asked, allowed }
    }

    /// Kept for plugin `id` under `store`, whole.
    pub fn write(self, storage: &dyn Storage, store: &Path, id: &str) -> std::io::Result<()> {
        let text = json!({ "asked": self.asked, "allowed": self.allowed }).to_string();
        storage.write_whole(&store.join(id).join(GRANT_FILE), text.as_bytes())
    }
}

/// Whether `domain` is one a manifest may name: a host name in lower case (letters, digits, `-`,
/// dots between its parts), or `*.` and one, for it and every name under it.
pub fn valid_domain(domain: &str) -> bool {
    let name = domain.strip_prefix("*.").unwrap_or(domain);
    let parts_hold = name.split('.').all(|part| {
        !part.is_empty()
            && part.len() <= 63
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    });
    !name.is_empty() && name.len() <= 253 && parts_hold
}

/// The host `url` reaches, in lower case, without its port, a dot at its end or the user and
/// password before an `@`; none if it isn't an http or https address with one.
pub fn host_of(url: &str) -> Option<String> {
    let lower = url.get(..8).map(str::to_ascii_lowercase).unwrap_or_default();
    let rest = if lower.starts_with("https://") {
        &url[8..]
    } else if lower.starts_with("http://") {
        &url[7..]
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        // an IPv6 address, kept as written between its brackets
        &inner[..inner.find(']')?]
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Whether `host` is one of `domains` (every host, if they are none): the same name, or one under a
/// `*.` domain's. A host holding anything but letters, digits, `-`, `_` and dots reaches none of
/// them: the platform may read an escape (`%2e`) as some other host than the one written.
pub fn reaches(domains: &[String], host: &str) -> bool {
    if domains.is_empty() {
        return true;
    }
    let plain = host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b));
    plain
        && domains.iter().any(|domain| match domain.strip_prefix("*.") {
            Some(name) => host == name || host.strip_suffix(name).is_some_and(|start| start.ends_with('.')),
            None => host == domain,
        })
}

/// What a request a plugin makes may do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    /// Made.
    Go,
    /// Not made: the person hasn't chosen yet. The app shows the switch on its card from now on
    /// (the grant is kept as asked) and may say so.
    Asking,
    /// Not made: the person turned it off.
    Off,
    /// Not made: the address is outside the domains its manifest names.
    Outside(String),
}

impl Check {
    /// The error a request not made answers.
    pub fn error(&self) -> Option<ApiError> {
        match self {
            Check::Go => None,
            Check::Asking | Check::Off => Some(ApiError::new(
                "not_allowed",
                "the person hasn't let this plugin use the network: the Network switch on its card",
            )),
            Check::Outside(host) => Some(ApiError::new(
                "not_allowed",
                format!("`{host}` isn't one of the domains this plugin's manifest names (`network`)"),
            )),
        }
    }
}

/// Whether plugin `id` (kept under `store`), whose manifest names `domains`, may make a request of
/// `url`: kept as asked on its first request, so its card shows the switch.
pub fn check(storage: &dyn Storage, store: &Path, id: &str, domains: &[String], url: &str) -> Check {
    let Some(host) = host_of(url) else { return Check::Outside(String::new()) };
    if !reaches(domains, &host) {
        return Check::Outside(host);
    }
    // (one that can't be read just now: this request isn't made, and what was chosen stays)
    let Ok(grant) = Grant::to_change(store, id) else { return Check::Off };
    if grant.allowed {
        return Check::Go;
    }
    if grant.asked {
        return Check::Off;
    }
    let _ = Grant { asked: true, allowed: false }.write(storage, store, id);
    Check::Asking
}

/// The person turned plugin `id`'s network on or off (its card's switch): kept, and the message the
/// plugin is told it by (`{"type": "network", "allowed": …}`).
pub fn set(storage: &dyn Storage, store: &Path, id: &str, allowed: bool) -> std::io::Result<Value> {
    Grant { asked: true, allowed }.write(storage, store, id)?;
    Ok(json!({ "type": "network", "allowed": allowed }))
}

/// The most redirects one request is followed through.
pub const MOST_REDIRECTS: usize = 10;

/// The longest address a request is made of.
pub const LONGEST_URL: usize = 8192;

/// The headers that go only with a body: left off when a redirect turns a request into a GET.
const BODY_HEADERS: [&str; 5] =
    ["content-type", "content-length", "content-encoding", "content-language", "content-location"];

/// The headers that go only to the origin they were written for: left off when a redirect leads
/// to another.
const CREDENTIALS: [&str; 3] = ["authorization", "cookie", "proxy-authorization"];

/// What a request came to: the last answer and the address it came from (another than the one
/// asked once a redirect was followed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Followed {
    pub response: Response,
    pub url: String,
}

/// `request` made through `fetch` (the app's platform, which follows no redirect itself), each
/// redirect it is answered with followed here, up to [`MOST_REDIRECTS`], and only to an address
/// [`reaches`] finds in `domains`. A redirect elsewhere (or to an address that isn't http or
/// https, or one too many) isn't made: its answer comes back with an error saying why. A 303, or a
/// 301 or 302 answering a POST, goes on as a GET without the body; a 307 or 308 goes on as it
/// was; the credentials (`Authorization`, `Cookie`) go on only to the same origin.
pub fn follow(domains: &[String], mut request: Request, mut fetch: impl FnMut(Request) -> Response) -> Followed {
    let mut redirects = 0;
    loop {
        let response = fetch(request.clone());
        let status = response.status;
        let location = matches!(status, 301 | 302 | 303 | 307 | 308)
            .then(|| response.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("location")))
            .flatten()
            .map(|(_, value)| value.clone());
        let Some(location) = location else { return Followed { response, url: request.url } };
        let stopped = |why: String| Followed {
            response: Response { error: Some(why), ..response.clone() },
            url: request.url.clone(),
        };
        let next = resolve(&request.url, &location).filter(|next| next.len() <= LONGEST_URL);
        let Some((next, host)) = next.and_then(|next| host_of(&next).map(|host| (next, host))) else {
            return stopped("redirected to an address that isn't http or https".to_owned());
        };
        if !reaches(domains, &host) {
            return stopped(format!(
                "redirected to `{host}`, which isn't one of the domains this plugin's manifest names (`network`)"
            ));
        }
        redirects += 1;
        if redirects > MOST_REDIRECTS {
            return stopped(format!("redirected more than {MOST_REDIRECTS} times"));
        }
        let get =
            (status == 303 && request.method != "HEAD") || (matches!(status, 301 | 302) && request.method == "POST");
        if get {
            request.method = "GET".to_owned();
            request.body.clear();
            request.headers.retain(|(name, _)| !BODY_HEADERS.contains(&name.to_ascii_lowercase().as_str()));
        }
        if origin_of(&next) != origin_of(&request.url) {
            request.headers.retain(|(name, _)| !CREDENTIALS.contains(&name.to_ascii_lowercase().as_str()));
        }
        request.url = next;
    }
}

/// `url`'s scheme and host (and port, as written), in lower case.
fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or_default();
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    format!("{}://{}", scheme.to_ascii_lowercase(), host_port.to_ascii_lowercase())
}

/// Where a redirect's `location` leads from the http or https address `base`: an http or https
/// address of its own, or one written from `base`'s (`//host/…`, `/path`, `path`, `../path`,
/// `?query`, `#part`); none if it leads anywhere else.
pub fn resolve(base: &str, location: &str) -> Option<String> {
    let location = location.trim();
    let scheme_end = location.find(':').filter(|&end| {
        let scheme = location.get(..end).unwrap_or_default();
        scheme.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
            && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
    });
    if let Some(end) = scheme_end {
        let scheme = location.get(..end).unwrap_or_default().to_ascii_lowercase();
        return (scheme == "http" || scheme == "https").then(|| location.to_owned());
    }
    let (scheme, rest) = base.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(authority_end);
    let path_end = after.find(['?', '#']).unwrap_or(after.len());
    let (path, after_path) = after.split_at(path_end);
    let query = after_path.split('#').next().unwrap_or_default();
    let (loc_path, loc_rest) = location.split_at(location.find(['?', '#']).unwrap_or(location.len()));
    let start = format!("{scheme}://{authority}");
    Some(if location.starts_with("//") {
        format!("{scheme}:{location}")
    } else if location.starts_with('/') {
        format!("{start}{}{loc_rest}", without_dots(loc_path))
    } else if location.is_empty() || location.starts_with('#') {
        format!("{start}{path}{query}{location}")
    } else if location.starts_with('?') {
        format!("{start}{path}{location}")
    } else {
        let folder = path.rfind('/').and_then(|end| path.get(..=end)).unwrap_or("/");
        format!("{start}{}{loc_rest}", without_dots(&format!("{folder}{loc_path}")))
    })
}

/// A path starting with `/`, its `.` and `..` parts taken out.
fn without_dots(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    let mut kept: Vec<&str> = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        match *part {
            "." | ".." => {
                if *part == ".." {
                    kept.pop();
                }
                if last {
                    kept.push("");
                }
            }
            part => kept.push(part),
        }
    }
    format!("/{}", kept.join("/"))
}

/// What a plugin's card shows its switch as: "Network", and the domains its manifest names.
pub fn label(domains: &[String]) -> String {
    const MOST_SHOWN: usize = 3;
    let shown = domains.iter().take(MOST_SHOWN).map(String::as_str).collect::<Vec<_>>().join(", ");
    match domains.len() {
        0 => "Network".to_owned(),
        n if n <= MOST_SHOWN => format!("Network: {shown}"),
        n => format!("Network: {shown} and {} more", n - MOST_SHOWN),
    }
}

#[cfg(test)]
mod tests;
