//! The pictures of a plugin's page and card: which addresses may stand for one, and whether what
//! came back is one. A picture is a file of the plugin's own: in its repository, or in its folder of
//! the app's list repository, and nowhere else.

use super::{Home, Problem, RAW};

/// The most pictures a page shows.
pub const MOST_PICTURES: usize = 10;
/// The most bytes of one, and pixels along a side.
pub const MOST_PICTURE: usize = 2 << 20;
pub const MOST_SIDE: u32 = 4096;
/// The most bytes of pictures an app keeps; the ones read longest ago go first.
pub const MOST_KEPT: u64 = 48 << 20;
/// How old a picture kept may be, in seconds, before it is asked for again.
pub const PICTURE_AGE: u64 = 24 * 60 * 60;

/// The longest address written for one, and the most folders deep.
const LONGEST: usize = 1000;
const DEEPEST: usize = 16;

/// A picture read and checked: PNG, JPEG or WebP by its bytes, and its size in pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Picture {
    /// `bytes` as a picture, if they are one the store shows.
    pub fn read(bytes: Vec<u8>) -> Result<Picture, Problem> {
        if bytes.len() > MOST_PICTURE {
            return Err(Problem::TooBig);
        }
        let (width, height) = size_of(&bytes).filter(|(w, h)| *w > 0 && *h > 0).ok_or(Problem::Unreadable)?;
        if width > MOST_SIDE || height > MOST_SIDE {
            return Err(Problem::TooBig);
        }
        Ok(Picture { bytes, width, height })
    }
}

/// Where the picture `written` in the README of `home` (or in its entry) is, under GitHub's files as
/// they are (`owner/name/HEAD/path`): a link relative to the README, or an address of the same
/// repository's files; none if it is anything else, leaves the plugin's place, or isn't named as a
/// PNG, JPEG or WebP.
pub fn address(home: &Home, written: &str) -> Option<String> {
    let written = written.trim();
    if written.len() > LONGEST || written.chars().any(|c| c.is_control() || c == '\\') {
        return None;
    }
    let bare = written.split(['?', '#']).next()?;
    let within = home.within();
    let own: Vec<String> = within.split('/').filter(|p| !p.is_empty()).map(str::to_owned).collect();
    let start = RAW.len() + 1;
    let raw = bare.get(..start).is_some_and(|s| s.eq_ignore_ascii_case(&format!("{RAW}/")));
    let (at, path) = if raw {
        let mut parts = bare.get(start..)?.splitn(3, '/');
        let repo = format!("{}/{}", parts.next()?, parts.next()?);
        if !repo.eq_ignore_ascii_case(&home.repo) {
            return None;
        }
        let rest = parts.next()?;
        // a branch may go by its long name
        let (long, rest) = rest.strip_prefix("refs/heads/").map_or(("", rest), |more| ("refs/heads/", more));
        let (branch, path) = rest.split_once('/')?;
        let plain = branch.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        if branch.is_empty() || !plain || branch.bytes().all(|b| b == b'.') {
            return None;
        }
        (format!("{long}{branch}"), steps(path, Vec::new())?)
    } else if bare.contains(':') || bare.starts_with("//") {
        return None;
    } else if let Some(from_top) = bare.strip_prefix('/') {
        ("HEAD".to_owned(), steps(from_top, Vec::new())?)
    } else {
        ("HEAD".to_owned(), steps(bare, own.clone())?)
    };
    let inside = path.len() > own.len() && path.len() <= DEEPEST && path.iter().zip(&own).all(|(a, b)| a == b);
    let name = path.last()?.to_ascii_lowercase();
    let named = [".png", ".jpg", ".jpeg", ".webp"].iter().any(|e| name.len() > e.len() && name.ends_with(e));
    if !inside || !named {
        return None;
    }
    let path: Vec<String> = path.iter().map(|p| encoded(p)).collect();
    Some(format!("{}/{at}/{}", home.repo, path.join("/")))
}

/// Whether `address` is one [`address`] gives.
pub(super) fn is_address(address: &str) -> bool {
    let mut parts = address.splitn(3, '/');
    let (Some(owner), Some(name)) = (parts.next(), parts.next()) else { return false };
    let home = Home::of_repo(&format!("{owner}/{name}"));
    home.holds_up() && self::address(&home, &format!("{RAW}/{address}")).as_deref() == Some(address)
}

/// The folders and the file `path` goes through from `from`, each read from its percent signs; none
/// if it goes above the top, or one couldn't be a file's name.
fn steps(path: &str, from: Vec<String>) -> Option<Vec<String>> {
    let mut steps = from;
    for part in path.split('/') {
        let part = decoded(part)?;
        match part.as_str() {
            "." => {}
            ".." => {
                steps.pop()?;
            }
            "" => return None,
            part if part.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':')) => return None,
            _ => steps.push(part),
        }
    }
    Some(steps)
}

fn decoded(part: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(part.len());
    let mut rest = part.bytes();
    while let Some(b) = rest.next() {
        if b == b'%' {
            let digit = |b: Option<u8>| char::from(b?).to_digit(16);
            bytes.push(u8::try_from(digit(rest.next())? * 16 + digit(rest.next())?).ok()?);
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8(bytes).ok()
}

fn encoded(part: &str) -> String {
    let mut out = String::with_capacity(part.len());
    for b in part.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The size in pixels the picture `bytes` says it has, if it is a PNG, a JPEG or a WebP.
fn size_of(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return (bytes.get(12..16)? == b"IHDR").then_some(()).and_then(|()| Some((be32(bytes, 16)?, be32(bytes, 20)?)));
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return jpeg_size(bytes);
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12)? == b"WEBP" {
        return match bytes.get(12..16)? {
            b"VP8X" => Some((le24(bytes, 24)? + 1, le24(bytes, 27)? + 1)),
            b"VP8L" if bytes.get(20) == Some(&0x2F) => {
                let bits = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
                Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
            }
            b"VP8 " if bytes.get(23..26)? == [0x9D, 0x01, 0x2A] => {
                let side =
                    |at| bytes.get(at..at + 2)?.try_into().ok().map(|b| u32::from(u16::from_le_bytes(b) & 0x3FFF));
                Some((side(26)?, side(28)?))
            }
            _ => None,
        };
    }
    None
}

/// A JPEG's size, from its frame's header, its segments before that passed over.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        match marker {
            // a fill byte; a marker with nothing after it
            0xFF => at += 1,
            0x01 | 0xD0..=0xD7 => at += 2,
            // a frame's header (not a table's: C4, C8, CC)
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                return Some((be16(bytes, at + 7)?, be16(bytes, at + 5)?));
            }
            // the picture itself, or its end, before any frame
            0xD8..=0xDA => return None,
            _ => {
                let length = be16(bytes, at + 2)?;
                if length < 2 {
                    return None;
                }
                at += 2 + usize::try_from(length).ok()?;
            }
        }
    }
}

fn be16(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?)))
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn le24(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at + 3)?;
    Some(b.iter().rev().fold(0, |n, &b| (n << 8) | u32::from(b)))
}
