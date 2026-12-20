//! The plugin store's requests on the desktop: made by the system's `curl` (Windows 10 and later and
//! macOS have it; the Linux packages recommend it). A request is made
//! whole, following no redirect (the core follows those it may),
//! the answer's headers read from curl's output and its body from a file of its own.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use tooncraft_core::plugins::registry::RegistryNetwork;
use tooncraft_core::plugins::{PluginHeader, PluginRequest, PluginResponse};

/// The most bytes of an answer: a plugin file's most.
const MOST_BODY: u64 = 32 << 20;
/// How long a request may take, and its connection (seconds).
const MOST_TIME: &str = "120";
const MOST_CONNECT: &str = "30";

/// What the desktop says when there is no `curl` to make a request with.
pub const NO_CURL: &str = "the plugin store needs curl, which isn't installed";

/// The store's network through `curl`, its answers' bodies kept in `work` while they are read.
pub struct CurlNetwork {
    pub work: PathBuf,
}

/// An answer that couldn't be had, and why.
fn failed(why: impl Into<String>) -> PluginResponse {
    PluginResponse { status: 0, headers: Vec::new(), body: Vec::new(), error: Some(why.into()) }
}

/// The last block of headers curl printed (a proxy's or a `100 Continue` come before the answer's):
/// its status and its headers.
pub fn read_head(printed: &str) -> Option<(u16, Vec<PluginHeader>)> {
    let blocks: Vec<&str> = printed.split("\r\n\r\n").filter(|b| b.trim_start().starts_with("HTTP/")).collect();
    let last = blocks.last()?;
    let mut lines = last.trim_start().lines();
    let status = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let headers = lines
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            Some(PluginHeader { name: name.trim().to_owned(), value: value.trim().to_owned() })
        })
        .collect();
    Some((status, headers))
}

impl RegistryNetwork for CurlNetwork {
    fn fetch(&self, request: PluginRequest) -> PluginResponse {
        static MADE: AtomicU64 = AtomicU64::new(0);
        if request.method != "GET" {
            return failed("the plugin store only reads");
        }
        if let Err(e) = std::fs::create_dir_all(&self.work) {
            return failed(e.to_string());
        }
        let body = self.work.join(format!("answer-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed)));
        let mut curl = Command::new("curl");
        curl.args(["--silent", "--show-error", "--proto", "=https,http", "--max-time", MOST_TIME])
            .args(["--connect-timeout", MOST_CONNECT, "--max-filesize", &MOST_BODY.to_string()])
            .args(["--dump-header", "-", "--output"])
            .arg(&body);
        for h in &request.headers {
            // (a header that could pass for two never goes)
            if !h.name.chars().any(|c| c.is_control() || c == ':') && !h.value.chars().any(char::is_control) {
                curl.arg("--header").arg(format!("{}: {}", h.name, h.value));
            }
        }
        curl.arg("--url").arg(&request.url);
        #[cfg(windows)]
        {
            // no console window over the app's
            use std::os::windows::process::CommandExt;
            curl.creation_flags(0x0800_0000);
        }
        let ran = curl.output();
        let read = std::fs::read(&body).unwrap_or_default();
        let _ = std::fs::remove_file(&body);
        let out = match ran {
            Ok(out) => out,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return failed(NO_CURL),
            Err(e) => return failed(e.to_string()),
        };
        let printed = String::from_utf8_lossy(&out.stdout);
        match read_head(&printed) {
            Some((status, headers)) => PluginResponse { status, headers, body: read, error: None },
            None => failed(String::from_utf8_lossy(&out.stderr).trim().to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn the_last_head_curl_prints_is_the_answer_s() {
        let printed = "HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 302\r\nlocation: https://x.example/a\r\nETag: \"v1\"\r\n\r\n";
        let (status, headers) = read_head(printed).unwrap();
        assert_eq!(status, 302);
        assert_eq!(headers[0].name, "location");
        assert_eq!(headers[1].value, "\"v1\"");
        assert_eq!(read_head(""), None);
        assert_eq!(read_head("curl: (6) Could not resolve host"), None);
    }

    /// A server on this computer answering every request with `answer`, once each, for `times`
    /// requests; what it was asked comes back on the channel.
    fn serve(answer: &'static [u8], times: usize) -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (told, asked) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(times) {
                let mut stream = stream.unwrap();
                let mut got = [0_u8; 4096];
                let n = stream.read(&mut got).unwrap_or(0);
                let _ = told.send(String::from_utf8_lossy(&got[..n]).into_owned());
                let _ = stream.write_all(answer);
            }
        });
        (format!("http://127.0.0.1:{port}"), asked)
    }

    fn net(name: &str) -> CurlNetwork {
        CurlNetwork { work: std::env::temp_dir().join(format!("tooncraft-curl-{name}-{}", std::process::id())) }
    }

    fn get(url: &str, headers: &[(&str, &str)]) -> PluginRequest {
        let headers =
            headers.iter().map(|(n, v)| PluginHeader { name: (*n).to_owned(), value: (*v).to_owned() }).collect();
        PluginRequest { method: "GET".to_owned(), url: url.to_owned(), headers, body: Vec::new() }
    }

    #[test]
    fn a_request_is_made_whole_by_curl_and_follows_no_redirect() {
        if Command::new("curl").arg("--version").output().is_err() {
            eprintln!("no curl here: skipped");
            return;
        }
        let (at, asked) = serve(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nETag: \"a\"\r\n\r\nhello", 1);
        let answer = net("get").fetch(get(&format!("{at}/plugins.json"), &[("If-None-Match", "\"z\"")]));
        assert_eq!((answer.status, answer.body.as_slice(), answer.error.as_deref()), (200, &b"hello"[..], None));
        assert!(answer.headers.iter().any(|h| h.name == "ETag" && h.value == "\"a\""));
        let request = asked.recv().unwrap();
        assert!(request.starts_with("GET /plugins.json"), "{request}");
        assert!(request.contains("If-None-Match: \"z\""), "{request}");
        // a redirect comes back as it was answered
        let (at, _) = serve(b"HTTP/1.1 302 Found\r\nLocation: https://example.com/x\r\nContent-Length: 0\r\n\r\n", 1);
        let answer = net("redirect").fetch(get(&format!("{at}/x"), &[]));
        assert_eq!(answer.status, 302);
        assert!(answer.headers.iter().any(|h| h.name == "Location" && h.value == "https://example.com/x"));
        // nothing there: status 0 and why
        let answer = net("none").fetch(get("http://127.0.0.1:9/none", &[]));
        assert_eq!(answer.status, 0);
        assert!(answer.error.is_some());
    }
}
