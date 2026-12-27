//! Small files the host keeps in the app's folders (a plugin's folders, its network switch, the
//! store's notes), read to be changed and written again: one that can't be read just now is never
//! taken for one that isn't there and written over, and one that is damaged is put aside first.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::DeserializeOwned;

/// How often a file that can't be read is tried, and how long is waited between: another program
/// (a virus scanner, a sync client) has it open for a moment.
const TRIES: u32 = 3;
const WAIT: Duration = Duration::from_millis(20);
/// The most damaged copies of one file kept beside it.
const MOST_ASIDE: u32 = 9;

/// The file at `path`, of `most` bytes at most; none if there is none. An error if it is there and
/// can't be read, after trying again: what it holds isn't known, so nothing may be written over it.
pub fn read(path: &Path, most: usize) -> Result<Option<Vec<u8>>> {
    let mut tried = 0;
    loop {
        tried += 1;
        match read_once(path, most) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) if tried < TRIES && e.kind() != ErrorKind::FileTooLarge => {
                log::debug!("{} can't be read just now: {e}", path.display());
                std::thread::sleep(WAIT);
            }
            answer => return answer.map(Some),
        }
    }
}

fn read_once(path: &Path, most: usize) -> Result<Vec<u8>> {
    let facts = std::fs::symlink_metadata(path)?;
    if !facts.is_file() {
        // (nothing the host keeps is anything but a file)
        return Err(Error::from(ErrorKind::NotFound));
    }
    if facts.len() > most as u64 {
        return Err(Error::from(ErrorKind::FileTooLarge));
    }
    std::fs::read(path)
}

/// What the file at `path` holds, to be changed and written again: `T`'s default if there is none,
/// or it is damaged (then it is put aside first, see [`put_aside`]). An error if it can't be read:
/// whoever asked leaves it as it is.
pub fn to_change<T: DeserializeOwned + Default>(path: &Path, most: usize) -> Result<T> {
    let damage = match read(path, most) {
        Ok(None) => return Ok(T::default()),
        Ok(Some(bytes)) => match serde_json::from_slice(&bytes) {
            Ok(kept) => return Ok(kept),
            Err(e) => e.to_string(),
        },
        Err(e) if e.kind() == ErrorKind::FileTooLarge => e.to_string(),
        Err(e) => return Err(e),
    };
    let aside = put_aside(path)?;
    log::warn!("{} is damaged ({damage}): put aside as {}", path.display(), aside.display());
    Ok(T::default())
}

/// The damaged file at `path` moved beside it, as `<its name>.damaged` (`.damaged-2` and on if one
/// is there): someone may still get what it held. With [`MOST_ASIDE`] there already it goes in
/// place of the last.
pub fn put_aside(path: &Path) -> Result<PathBuf> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| Error::from(ErrorKind::InvalidInput))?;
    let aside = |n: u32| match n {
        1 => path.with_file_name(format!("{name}.damaged")),
        n => path.with_file_name(format!("{name}.damaged-{n}")),
    };
    let free = (1..=MOST_ASIDE).map(aside).find(|to| std::fs::symlink_metadata(to).is_err());
    let to = free.unwrap_or_else(|| aside(MOST_ASIDE));
    std::fs::rename(path, &to)?;
    Ok(to)
}

/// A file nobody can read until this is dropped, though it can be moved and written over all the same.
#[cfg(test)]
pub(crate) struct Unreadable {
    #[cfg(windows)]
    _open: std::fs::File,
    #[cfg(unix)]
    path: PathBuf,
}

#[cfg(test)]
impl Unreadable {
    /// None where it can be read even so (as root).
    pub(crate) fn new(path: &Path) -> Option<Unreadable> {
        #[cfg(windows)]
        let shut = {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_SHARE_DELETE: u32 = 4;
            let open = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_DELETE).open(path).unwrap();
            Unreadable { _open: open }
        };
        #[cfg(unix)]
        let shut = {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).unwrap();
            Unreadable { path: path.to_owned() }
        };
        std::fs::read(path).is_err().then_some(shut)
    }
}

#[cfg(all(test, unix))]
impl Drop for Unreadable {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o644));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    type Map = BTreeMap<String, u32>;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("craft-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_that_cant_be_read_is_no_file_that_isnt_there() {
        let dir = dir("read");
        let path = dir.join("notes.json");
        assert_eq!(read(&path, 100).unwrap(), None);
        assert_eq!(to_change::<Map>(&path, 100).unwrap(), Map::new());
        std::fs::write(&path, br#"{"a":1}"#).unwrap();
        assert_eq!(to_change::<Map>(&path, 100).unwrap(), Map::from([("a".to_owned(), 1)]));
        if let Some(_shut) = Unreadable::new(&path) {
            assert!(read(&path, 100).is_err() && to_change::<Map>(&path, 100).is_err());
        }
        assert_eq!(std::fs::read(&path).unwrap(), br#"{"a":1}"#, "as it was, nothing put aside");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_open_elsewhere_for_a_moment_is_read_once_it_is_free() {
        let dir = dir("moment");
        let path = dir.join("notes.json");
        std::fs::write(&path, b"{}").unwrap();
        let held = Unreadable::new(&path);
        let freed = std::thread::spawn(move || {
            std::thread::sleep(WAIT / 2);
            drop(held);
        });
        assert_eq!(read(&path, 100).unwrap().as_deref(), Some(&b"{}"[..]));
        freed.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_file_is_put_aside_each_under_its_own_name() {
        let dir = dir("aside");
        let path = dir.join("notes.json");
        for bad in ["{\"a\":", "[]", "{\"a\":1,\"b\":2}"] {
            std::fs::write(&path, bad).unwrap();
            // (the last is whole, and too large)
            assert_eq!(to_change::<Map>(&path, 10).unwrap(), Map::new(), "{bad}");
            assert!(!path.exists());
        }
        let held = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
        assert_eq!(held("notes.json.damaged"), "{\"a\":");
        assert_eq!(held("notes.json.damaged-2"), "[]");
        assert_eq!(held("notes.json.damaged-3"), "{\"a\":1,\"b\":2}");
        for n in 0..12 {
            std::fs::write(&path, format!("bad {n}")).unwrap();
            put_aside(&path).unwrap();
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), MOST_ASIDE as usize);
        assert_eq!((held("notes.json.damaged"), held("notes.json.damaged-9")), ("{\"a\":".into(), "bad 11".into()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
