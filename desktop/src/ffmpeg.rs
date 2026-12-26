//! Where ffmpeg is, on the systems that use it (Linux, and Macs for the files macOS can't read): on
//! the PATH, or in the places it is usually installed to. An app started from the Finder or a menu
//! doesn't get the PATH a terminal sets up, so what a package manager installed isn't on it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where package managers put programs, looked in after the PATH.
#[cfg(target_os = "macos")]
const USUAL: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];
#[cfg(not(target_os = "macos"))]
const USUAL: &[&str] = &[
    "/usr/bin",
    "/usr/local/bin",
    "/snap/bin",
    "/var/lib/flatpak/exports/bin",
    "/run/current-system/sw/bin",
    "/home/linuxbrew/.linuxbrew/bin",
];

/// Whether `path` is a program that can be started.
fn runs(path: &Path) -> bool {
    let Ok(facts) = std::fs::metadata(path) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        facts.is_file() && facts.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    facts.is_file()
}

/// The program `name` in the first folder that has it: those of `path` (a PATH), then `usual`.
fn find_in(name: &str, path: Option<&OsStr>, usual: &[&str]) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let on_path = path.map(|p| std::env::split_paths(p).collect::<Vec<_>>()).unwrap_or_default();
    let folders = on_path.into_iter().chain(usual.iter().map(PathBuf::from));
    // (an empty entry is the folder the app was started in: nothing is run from there)
    folders.filter(|f| f.is_absolute()).map(|f| f.join(&file)).find(|p| runs(p))
}

/// Where the program `name` (ffmpeg or ffprobe) is. Looked up each time: it may be installed while
/// the app runs.
fn find(name: &str) -> Option<PathBuf> {
    find_in(name, std::env::var_os("PATH").as_deref(), USUAL)
}

/// `name` (ffmpeg or ffprobe), to be started from where it is. Where it isn't installed, starting it
/// fails with [`std::io::ErrorKind::NotFound`].
pub fn command(name: &str) -> Command {
    Command::new(find(name).unwrap_or_else(|| name.into()))
}

/// Whether ffmpeg, and the program beside it that says what a file is, are installed.
#[cfg_attr(windows, allow(dead_code))]
pub fn installed() -> bool {
    find("ffmpeg").is_some() && find("ffprobe").is_some()
}

/// What ffmpeg said went wrong (its last line), for the log: without the file's path.
pub fn said(errors: &[u8], file: &str) -> String {
    let text = String::from_utf8_lossy(errors);
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("nothing");
    if file.is_empty() { line.to_owned() } else { line.replace(file, "the file") }
}

/// A file's kind by its name, for the log ("mp4"): never its name.
pub fn kind(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_else(|| "nameless".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder with a program `name` in it.
    fn with_program(root: &Path, folder: &str, name: &str) -> PathBuf {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&file, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        file
    }

    #[test]
    fn ffmpeg_is_found_on_the_path_and_where_package_managers_put_it() {
        let root = std::env::temp_dir().join(format!("tooncraft-ffmpeg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let brew = with_program(&root, "brew", "ffmpeg");
        let local = with_program(&root, "local", "ffmpeg");
        // a folder named as the program is, and one without it, are passed by
        let empty = root.join("empty");
        std::fs::create_dir_all(empty.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX))).unwrap();
        let usual: Vec<String> =
            ["empty", "brew", "local"].iter().map(|f| root.join(f).to_string_lossy().into_owned()).collect();
        let usual: Vec<&str> = usual.iter().map(String::as_str).collect();
        // the PATH a Mac app gets from the Finder has none of them: found all the same
        let bare = std::env::join_paths([&empty]).unwrap();
        assert_eq!(find_in("ffmpeg", Some(&bare), &usual), Some(brew.clone()));
        assert_eq!(find_in("ffmpeg", None, &usual), Some(brew));
        // the PATH's own comes first
        let own = std::env::join_paths([empty.clone(), root.join("local")]).unwrap();
        assert_eq!(find_in("ffmpeg", Some(&own), &usual), Some(local));
        // nowhere, or only by a path from the folder the app was started in
        assert_eq!(find_in("ffprobe", Some(&own), &usual), None);
        assert_eq!(find_in("ffmpeg", Some(OsStr::new("")), &[]), None);
        assert_eq!(find_in("ffmpeg", Some(OsStr::new(".")), &["bin"]), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cant_be_started_isnt_ffmpeg() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("tooncraft-ffmpeg-mode-{}", std::process::id()));
        let file = with_program(&root, "bin", "ffmpeg");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(find_in("ffmpeg", None, &[&root.join("bin").to_string_lossy()]), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_goes_to_the_log_has_no_path_in_it() {
        let errors = b"/home/me/My film.mp4: Invalid data found when processing input\n\n";
        assert_eq!(said(errors, "/home/me/My film.mp4"), "the file: Invalid data found when processing input");
        assert_eq!(said(b"", "x"), "nothing");
        assert_eq!(kind(Path::new("/home/me/My film.MP4")), "mp4");
        assert_eq!(kind(Path::new("film")), "nameless");
    }
}
