// SPDX-License-Identifier: GPL-3.0-only

//! The user's playlists and the file they are kept in.

use crate::model::{Playlist, PlaylistId};
use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{ErrorKind, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::{fs, process};

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    playlists: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    id: PlaylistId,
    name: String,
    tracks: Vec<StoredPath>,
}

/// JSON strings cannot hold file names that are not UTF-8, so those are kept as bytes.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum StoredPath {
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

/// Reads and writes the playlist file.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    /// Set when the existing file could be neither read nor moved aside.
    read_only: bool,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            read_only: false,
        }
    }

    /// Reads the playlists. If the file is unusable it is moved aside, and the error says so.
    pub fn load(&mut self) -> Result<Vec<Playlist>, anyhow::Error> {
        let error = match fs::read(&self.path) {
            Ok(bytes) => match parse(&bytes) {
                Ok(playlists) => return Ok(playlists),
                Err(why) => why,
            },
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(why) => why.into(),
        };
        let backup = self.backup_path();
        match fs::rename(&self.path, &backup) {
            Ok(()) => Err(error.context(format!("moved to {}", backup.display()))),
            Err(why) => {
                self.read_only = true;
                Err(error.context(format!("could not be backed up: {why}")))
            }
        }
    }

    /// Replaces the file as a whole, so that a crash leaves either the old or the new one.
    pub fn save(&self, playlists: &[Playlist]) -> anyhow::Result<()> {
        if self.read_only {
            bail!("{} is unreadable", self.path.display());
        }
        let document = Document {
            version: VERSION,
            playlists: playlists
                .iter()
                .map(|p| Record {
                    id: p.id,
                    name: p.name.clone(),
                    tracks: p.tracks.iter().map(|t| t.as_path().into()).collect(),
                })
                .collect(),
        };
        let json = serde_json::to_vec_pretty(&document)?;
        // Write through a symbolic link instead of replacing it.
        let target = fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        let dir = target.parent().context("no parent directory")?;
        fs::create_dir_all(dir)?;
        let temporary = dir.join(format!(".playlists-{}.tmp", process::id()));
        let written = fs::File::create(&temporary)
            .and_then(|mut file| {
                file.write_all(&json)?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&temporary, &target));
        if written.is_err() {
            _ = fs::remove_file(&temporary);
        }
        written.with_context(|| format!("writing {}", target.display()))
    }

    fn backup_path(&self) -> PathBuf {
        (1u32..)
            .map(|n| self.path.with_extension(format!("json.bak{n}")))
            .find(|path| fs::symlink_metadata(path).is_err())
            .unwrap_or_else(|| self.path.with_extension("json.bak"))
    }
}

fn parse(bytes: &[u8]) -> anyhow::Result<Vec<Playlist>> {
    let document: Document = serde_json::from_slice(bytes)?;
    if document.version > VERSION {
        bail!("written by a newer version");
    }
    let mut playlists: Vec<Playlist> = Vec::with_capacity(document.playlists.len());
    for record in document.playlists {
        let id = if playlists.iter().any(|p| p.id == record.id) {
            free_id(&playlists)
        } else {
            record.id
        };
        playlists.push(Playlist {
            id,
            name: record.name,
            tracks: record.tracks.into_iter().map(Into::into).collect(),
        });
    }
    Ok(playlists)
}

fn free_id(playlists: &[Playlist]) -> PlaylistId {
    let highest = playlists.iter().map(|p| p.id).max().unwrap_or(0);
    highest.checked_add(1).unwrap_or_else(|| {
        (1..)
            .find(|id| playlists.iter().all(|p| p.id != *id))
            .unwrap_or_default()
    })
}

fn find(playlists: &mut [Playlist], id: PlaylistId) -> Option<&mut Playlist> {
    playlists.iter_mut().find(|p| p.id == id)
}

/// The name as it would be stored, or `None` if it is blank.
fn clean_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The name, with a number added if another playlist has it already.
pub fn unused_name(playlists: &[Playlist], name: &str) -> String {
    let name = name.trim();
    let is_unused = |name: &String| playlists.iter().all(|p| p.name != *name);
    std::iter::once(name.to_owned())
        .chain((2u32..).map(|n| format!("{name} ({n})")))
        .find(is_unused)
        .unwrap_or_else(|| name.to_owned())
}

/// Adds a playlist at the end. Returns `None` if the name is blank.
pub fn create(
    playlists: &mut Vec<Playlist>,
    name: &str,
    tracks: Vec<PathBuf>,
) -> Option<PlaylistId> {
    let name = clean_name(name)?;
    let id = free_id(playlists);
    playlists.push(Playlist { id, name, tracks });
    Some(id)
}

// The functions below return whether they changed anything.

pub fn rename(playlists: &mut [Playlist], id: PlaylistId, name: &str) -> bool {
    match (clean_name(name), find(playlists, id)) {
        (Some(name), Some(playlist)) => {
            playlist.name = name;
            true
        }
        _ => false,
    }
}

pub fn delete(playlists: &mut Vec<Playlist>, id: PlaylistId) -> bool {
    let before = playlists.len();
    playlists.retain(|p| p.id != id);
    playlists.len() != before
}

pub fn add(playlists: &mut [Playlist], id: PlaylistId, track: &Path) -> bool {
    let Some(playlist) = find(playlists, id) else {
        return false;
    };
    playlist.tracks.push(track.to_owned());
    true
}

pub fn remove(playlists: &mut [Playlist], id: PlaylistId, position: usize) -> bool {
    match find(playlists, id) {
        Some(playlist) if position < playlist.tracks.len() => {
            playlist.tracks.remove(position);
            true
        }
        _ => false,
    }
}

/// Moves a track by `offset` places, stopping at either end.
pub fn shift(playlists: &mut [Playlist], id: PlaylistId, position: usize, offset: i32) -> bool {
    let Some(playlist) = find(playlists, id) else {
        return false;
    };
    if position >= playlist.tracks.len() {
        return false;
    }
    let target = position
        .saturating_add_signed(offset as isize)
        .min(playlist.tracks.len() - 1);
    if target == position {
        return false;
    }
    let track = playlist.tracks.remove(position);
    playlist.tracks.insert(target, track);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Playlist> {
        let mut playlists = Vec::new();
        let tracks = ["/a", "/b", "/a", "/c"].map(PathBuf::from).to_vec();
        create(&mut playlists, "  Mix ", tracks);
        playlists
    }

    #[test]
    fn round_trip_with_odd_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::new(dir.path().join("sub/playlists.json"));
        assert_eq!(store.load().unwrap(), []);
        let mut playlists = sample();
        let odd = PathBuf::from(OsString::from_vec(b"/m\xff/100% #1 \xc3\xa9.mp3".to_vec()));
        add(&mut playlists, 1, &odd);
        store.save(&playlists).unwrap();
        assert_eq!(store.load().unwrap(), playlists);
        // Overwriting works, and no temporary file stays behind.
        store.save(&playlists).unwrap();
        assert_eq!(fs::read_dir(dir.path().join("sub")).unwrap().count(), 1);
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        for n in 1..=2 {
            let content = format!("{{ broken {n}");
            fs::write(&path, &content).unwrap();
            let mut store = Store::new(path.clone());
            assert!(store.load().is_err());
            let backup = dir.path().join(format!("playlists.json.bak{n}"));
            assert_eq!(fs::read_to_string(backup).unwrap(), content);
            store.save(&sample()).unwrap();
            assert_eq!(store.load().unwrap(), sample());
        }
    }

    #[test]
    fn newer_and_wrongly_typed_files_are_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playlists.json");
        for content in [r#"{"version":99,"playlists":[]}"#, "[]", ""] {
            fs::write(&path, content).unwrap();
            assert!(Store::new(path.clone()).load().is_err());
            assert!(!path.exists());
        }
    }

    #[test]
    fn duplicate_ids_are_repaired() {
        let json = br#"{"version":1,"playlists":[
            {"id":1,"name":"a","tracks":[]},{"id":1,"name":"b","tracks":[]}]}"#;
        let playlists = parse(json).unwrap();
        assert_ne!(playlists[0].id, playlists[1].id);
    }

    #[test]
    fn names_are_trimmed_and_never_blank() {
        let mut playlists = sample();
        assert_eq!(playlists[0].name, "Mix");
        assert_eq!(create(&mut playlists, " \t", Vec::new()), None);
        assert!(!rename(&mut playlists, 1, "  "));
        assert!(rename(&mut playlists, 1, " New "));
        assert_eq!(playlists[0].name, "New");
        assert!(!rename(&mut playlists, 7, "x"));
    }

    #[test]
    fn unused_names() {
        let mut playlists = sample();
        assert_eq!(unused_name(&playlists, " Jazz "), "Jazz");
        assert_eq!(unused_name(&playlists, "Mix"), "Mix (2)");
        create(&mut playlists, "Mix (2)", Vec::new());
        assert_eq!(unused_name(&playlists, "Mix"), "Mix (3)");
    }

    #[test]
    fn editing_tracks() {
        let mut playlists = sample();
        let tracks = |p: &[Playlist]| -> String {
            p[0].tracks
                .iter()
                .map(|t| t.to_string_lossy()[1..].to_owned())
                .collect()
        };
        assert!(remove(&mut playlists, 1, 0));
        assert!(!remove(&mut playlists, 1, 3));
        assert_eq!(tracks(&playlists), "bac");
        assert!(shift(&mut playlists, 1, 0, 1));
        assert_eq!(tracks(&playlists), "abc");
        assert!(shift(&mut playlists, 1, 2, -9));
        assert_eq!(tracks(&playlists), "cab");
        assert!(!shift(&mut playlists, 1, 2, 1));
        assert!(!shift(&mut playlists, 1, 5, -1));
        assert!(add(&mut playlists, 1, Path::new("/b")));
        assert_eq!(tracks(&playlists), "cabb");
        assert!(delete(&mut playlists, 1));
        assert!(!delete(&mut playlists, 1));
    }
}
