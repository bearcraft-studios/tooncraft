//! A file that is there and can't be read, for the tests of what must not be written over it
//! meanwhile.

use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

/// A file nobody can read until this goes, though it can be moved and written over all the same.
pub(crate) struct Shut {
    #[cfg(windows)]
    _open: std::fs::File,
    #[cfg(unix)]
    path: PathBuf,
}

impl Shut {
    /// None where it can be read even so (as root).
    pub(crate) fn at(path: &Path) -> Option<Shut> {
        #[cfg(windows)]
        let shut = {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_SHARE_DELETE: u32 = 4;
            Shut { _open: std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_DELETE).open(path).unwrap() }
        };
        #[cfg(unix)]
        let shut = {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).unwrap();
            Shut { path: path.to_path_buf() }
        };
        std::fs::read(path).is_err().then_some(shut)
    }
}

#[cfg(unix)]
impl Drop for Shut {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
    }
}
