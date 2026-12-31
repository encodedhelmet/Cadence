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
    static COUNTER: AtomicU32 = AtomicU32::new(0);

    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let (temporary, mut file) = loop {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let temporary = target.with_file_name(format!(".cadence-{}-{n}.tmp", process::id()));
        match File::create_new(&temporary) {
            // Left behind by a crash. Process IDs are used again, in a sandbox most of all.
            Err(why) if why.kind() == ErrorKind::AlreadyExists => (),
            file => break (temporary, file?),
        }
    };
    if let Ok(old) = fs::metadata(&target) {
        _ = file.set_permissions(old.permissions());
    }
    let written = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temporary, &target));
    if written.is_err() {
        _ = fs::remove_file(&temporary);
    }
    written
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
