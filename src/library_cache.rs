// SPDX-License-Identifier: GPL-3.0-only

//! What earlier scans read, so that only new and changed files need to be opened.

use crate::files::{self, StoredPath};
use crate::model::{Track, TrackId};
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Another version may read tags differently, so it starts over.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Tells whether a file is still the one that was read. Times are in seconds and nanoseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    size: u64,
    modified: (i64, i64),
    /// Unlike the time above, programs cannot set this one back.
    changed: (i64, i64),
}

impl Stamp {
    pub fn of(path: &Path) -> Option<Self> {
        let file = fs::metadata(path).ok()?;
        Some(Self {
            size: file.size(),
            modified: (file.mtime(), file.mtime_nsec()),
            changed: (file.ctime(), file.ctime_nsec()),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub stamp: Stamp,
    pub track: Arc<Track>,
}

pub type Entries = HashMap<TrackId, Entry>;

#[derive(Serialize)]
struct Document<'a> {
    version: &'a str,
    tracks: Vec<Record<&'a Track>>,
}

#[derive(Deserialize)]
struct StoredDocument {
    tracks: Vec<Record<Track>>,
}

/// Read first, as the rest may look different in another version.
#[derive(Deserialize)]
struct Header {
    version: String,
}

#[derive(Serialize, Deserialize)]
struct Record<T> {
    path: StoredPath,
    stamp: Stamp,
    track: T,
}

/// The file that the tracks are kept in.
#[derive(Debug, Clone)]
pub struct Cache {
    path: PathBuf,
}

impl Cache {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Reads the cache. One that is missing or unusable counts as empty.
    pub fn load(&self) -> Entries {
        let result = match fs::read(&self.path) {
            Ok(bytes) => parse(&bytes),
            Err(why) if why.kind() == ErrorKind::NotFound => return Entries::new(),
            Err(why) => Err(why.into()),
        };
        result.unwrap_or_else(|why| {
            tracing::warn!(path = ?self.path, %why, "cannot use the library cache");
            Entries::new()
        })
    }

    pub fn save(&self, entries: &Entries) -> anyhow::Result<()> {
        let document = Document {
            version: VERSION,
            tracks: entries
                .iter()
                .map(|(id, entry)| Record {
                    path: (&**id).into(),
                    stamp: entry.stamp,
                    track: &*entry.track,
                })
                .collect(),
        };
        let json = serde_json::to_vec(&document)?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        files::replace(&self.path, &json)
            .with_context(|| format!("writing {}", self.path.display()))
    }
}

fn parse(bytes: &[u8]) -> anyhow::Result<Entries> {
    let Header { version } = serde_json::from_slice(bytes)?;
    ensure!(version == VERSION, "written by version {version}");
    let document: StoredDocument = serde_json::from_slice(bytes)?;
    let entries = document.tracks.into_iter().map(|record| {
        let id = TrackId::from(PathBuf::from(record.path));
        let track = Track {
            id: id.clone(),
            ..record.track
        };
        let entry = Entry {
            stamp: record.stamp,
            track: Arc::new(track),
        };
        (id, entry)
    });
    Ok(entries.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{scan, scan_cached};
    use crate::player::tests::wav;
    use std::ffi::OsStr;
    use std::fs::File;
    use std::os::unix::ffi::OsStrExt;
    use tempfile::TempDir;

    /// A music folder with a cache.
    struct Fixture {
        music: TempDir,
        other: TempDir,
        cache: Cache,
    }

    impl Fixture {
        fn new(names: &[&str]) -> Self {
            let other = tempfile::tempdir().unwrap();
            let fixture = Self {
                music: tempfile::tempdir().unwrap(),
                cache: Cache::new(other.path().join("new/library.json")),
                other,
            };
            for name in names {
                fixture.add(name);
            }
            fixture
        }

        fn add(&self, name: &str) {
            fs::write(self.music.path().join(name), wav(1)).unwrap();
        }

        /// The names of the tracks, with a star for those from a marked cache.
        fn scan(&self, fresh: bool) -> Vec<String> {
            let tracks = scan_cached(self.music.path(), &self.cache, fresh).unwrap();
            tracks.iter().map(|track| name(track)).collect()
        }

        /// Changes the titles in the cache, to tell its tracks from those read from files.
        fn mark(&self) {
            let mut entries = self.cache.load();
            assert!(!entries.is_empty());
            for entry in entries.values_mut() {
                Arc::make_mut(&mut entry.track).title = Some("cached".into());
            }
            self.cache.save(&entries).unwrap();
        }

        fn cached(&self) -> Vec<String> {
            let entries = self.cache.load();
            let mut names: Vec<_> = entries.values().map(|entry| name(&entry.track)).collect();
            names.sort();
            names
        }
    }

    fn name(track: &Track) -> String {
        let star = if track.title.is_some() { "*" } else { "" };
        let name = track.id.file_name().unwrap().to_string_lossy();
        format!("{name}{star}")
    }

    #[test]
    fn unchanged_files_are_not_read_again() {
        let f = Fixture::new(&["a.wav", "b.wav"]);
        assert_eq!(f.scan(false), ["a.wav", "b.wav"]);
        assert_eq!(
            scan_cached(f.music.path(), &f.cache, false),
            scan(f.music.path()),
            "nothing is lost in the cache"
        );
        f.mark();
        assert_eq!(f.scan(false), ["a.wav*", "b.wav*"]);
        assert_eq!(f.scan(true), ["a.wav", "b.wav"]);
        assert_eq!(f.scan(false), ["a.wav", "b.wav"]);
    }

    #[test]
    fn changed_files_are_read_again() {
        let f = Fixture::new(&["a.wav", "b.wav"]);
        f.scan(false);
        f.mark();
        // Some programs keep the time when they edit tags.
        let path = f.music.path().join("a.wav");
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        let mut bytes = wav(1);
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&path, bytes).unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_modified(modified).unwrap();
        assert_eq!(f.scan(false), ["a.wav", "b.wav*"]);
    }

    #[test]
    fn files_come_and_go() {
        let f = Fixture::new(&["a.wav", "b.wav"]);
        f.scan(false);
        f.mark();
        f.add("c.wav");
        fs::remove_file(f.music.path().join("a.wav")).unwrap();
        assert_eq!(f.scan(false), ["b.wav*", "c.wav"]);
        assert_eq!(f.cached(), ["b.wav*", "c.wav"]);
    }

    #[test]
    fn unusable_caches_are_rebuilt() {
        let f = Fixture::new(&["a.wav"]);
        f.scan(false);
        let valid = fs::read_to_string(&f.cache.path).unwrap();
        let version = format!("\"version\":\"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(valid.contains(&version));
        let old = valid.replace(&version, "\"version\":\"0\"");
        for unusable in ["garbage", "{}", &old] {
            fs::write(&f.cache.path, unusable).unwrap();
            assert!(f.cache.load().is_empty(), "{unusable}");
            assert_eq!(f.scan(false), ["a.wav"]);
            assert_eq!(f.cached(), ["a.wav"]);
        }
    }

    #[test]
    fn unreadable_tracks_are_tried_again() {
        let f = Fixture::new(&["a.wav"]);
        fs::write(f.music.path().join("broken.mp3"), "garbage").unwrap();
        assert_eq!(f.scan(false), ["a.wav", "broken.mp3"]);
        assert_eq!(f.cached(), ["a.wav"]);
    }

    #[test]
    fn odd_names_are_cached() {
        let f = Fixture::new(&[]);
        let path = f.music.path().join(OsStr::from_bytes(b"\xff.wav"));
        fs::write(&path, wav(1)).unwrap();
        f.scan(false);
        assert!(f.cache.load().contains_key(path.as_path()));
    }

    #[test]
    fn an_unchanged_cache_is_not_written() {
        let f = Fixture::new(&["a.wav"]);
        // Every write makes a new file. Held open, so that its number is not used again.
        let inode = || fs::metadata(&f.cache.path).unwrap().ino();
        f.scan(false);
        let first = inode();
        let _held = File::open(&f.cache.path).unwrap();
        f.scan(false);
        assert_eq!(inode(), first);
        f.add("b.wav");
        f.scan(false);
        assert_ne!(inode(), first);
    }

    #[test]
    fn a_cache_that_cannot_be_written_does_no_harm() {
        let mut f = Fixture::new(&["a.wav"]);
        let file = f.other.path().join("file");
        fs::write(&file, "").unwrap();
        f.cache = Cache::new(file.join("library.json"));
        assert_eq!(f.scan(false), ["a.wav"]);
    }
}
