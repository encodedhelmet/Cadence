// SPDX-License-Identifier: GPL-3.0-only

//! Writing files without leaving them half written, and keeping paths in JSON.

use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

/// Replaces a file as a whole, so that a crash leaves either the old or the new one. Keeps the
/// permissions of the old one, and writes through a symbolic link instead of replacing it.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_with(path, |file| file.write_all(bytes))
}

/// Like `replace`, for what is too large to have in memory.
pub fn replace_with<E: From<io::Error>>(
    path: &Path,
    write: impl FnOnce(&mut File) -> Result<(), E>,
) -> Result<(), E> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let (temporary, mut file) = temporary(&target)?;
    if let Ok(old) = fs::metadata(&target) {
        _ = file.set_permissions(old.permissions());
    }
    let written = write(&mut file)
        .and_then(|()| Ok(file.sync_all()?))
        .and_then(|()| Ok(fs::rename(&temporary, &target)?));
    if written.is_err() {
        _ = fs::remove_file(&temporary);
    }
    written
}

/// Writes a file that must not be there yet. If it is, it stays as it is, and this returns false.
pub fn create_with<E: From<io::Error>>(
    path: &Path,
    write: impl FnOnce(&mut File) -> Result<(), E>,
) -> Result<bool, E> {
    if fs::symlink_metadata(path).is_ok() {
        return Ok(false);
    }
    let (temporary, mut file) = temporary(path)?;
    let created = write(&mut file).and_then(|()| {
        file.sync_all()?;
        // Takes the name, which someone else may have done in the meantime. Renaming alone would
        // overwrite their file.
        match File::create_new(path) {
            Ok(_) => (),
            Err(why) if why.kind() == ErrorKind::AlreadyExists => return Ok(false),
            Err(why) => return Err(why.into()),
        }
        if let Err(why) = fs::rename(&temporary, path) {
            _ = fs::remove_file(path);
            return Err(why.into());
        }
        Ok(true)
    });
    if !matches!(created, Ok(true)) {
        _ = fs::remove_file(&temporary);
    }
    created
}

/// Creates a hidden file beside `target`.
fn temporary(target: &Path) -> io::Result<(PathBuf, File)> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);

    loop {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let temporary = target.with_file_name(format!(".cadence-{}-{n}.tmp", process::id()));
        match File::create_new(&temporary) {
            // Left behind by a crash. Process IDs are used again, in a sandbox most of all.
            Err(why) if why.kind() == ErrorKind::AlreadyExists => (),
            file => return Ok((temporary, file?)),
        }
    }
}

/// JSON strings cannot hold file names that are not UTF-8, so those are kept as bytes.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
pub enum StoredPath {
    Text(String),
    Bytes(Vec<u8>),
}

impl From<&Path> for StoredPath {
    fn from(path: &Path) -> Self {
        match path.to_str() {
            Some(text) => Self::Text(text.to_owned()),
            None => Self::Bytes(path.as_os_str().as_bytes().to_vec()),
        }
    }
}

impl From<StoredPath> for PathBuf {
    fn from(path: StoredPath) -> Self {
        match path {
            StoredPath::Text(text) => text.into(),
            StoredPath::Bytes(bytes) => OsString::from_vec(bytes).into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn files_are_replaced_as_a_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        replace(&path, b"one").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.path().join("link");
        symlink(&path, &link).unwrap();
        replace(&link, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        assert!(replace(&dir.path().join("gone/a"), b"").is_err());
    }

    #[test]
    fn files_that_are_there_are_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        let create = |bytes: &'static [u8]| create_with(&path, |file| file.write_all(bytes));
        assert!(create(b"one").unwrap());
        assert!(!create(b"two").unwrap());
        assert_eq!(fs::read(&path).unwrap(), b"one");
        fs::remove_file(&path).unwrap();
        let failed = create_with(&path, |_| Err(io::Error::other("no")));
        assert!(failed.is_err());
        // Someone else was faster.
        let late = create_with(&path, |_| fs::write(&path, "theirs"));
        assert!(!late.unwrap());
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn leftovers_of_a_crash_are_not_in_the_way() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..1_000 {
            let name = format!(".cadence-{}-{n}.tmp", process::id());
            fs::write(dir.path().join(name), "").unwrap();
        }
        let path = dir.path().join("a");
        replace(&path, b"one").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"one");
    }
}
