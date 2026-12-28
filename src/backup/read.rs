// SPDX-License-Identifier: GPL-3.0-only

//! Reading a backup. It may come from anywhere, so nothing in it is trusted.

use super::{
    Document, MUSIC, PLAYLISTS, Restored, SETTINGS, VERSION, archive_name, below, is_extra,
    is_plain, numbered,
};
use crate::import::one_line;
use crate::{files, fl, library};
use anyhow::{anyhow, bail};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;
use zip::result::ZipError;

/// Enough for hundreds of thousands of entries in playlists.
const MAX_JSON: u64 = 64 * 1024 * 1024;
/// How many times its own size a backup may hold. Cadence does not compress music, but the user may
/// have packed it again.
const MAX_RATIO: u128 = 100;

type Archive = ZipArchive<BufReader<File>>;

/// Copies the songs that are not here yet to `music_dir`, and returns the rest.
pub fn restore(path: &Path, music_dir: &Path) -> anyhow::Result<Restored> {
    if !path.metadata()?.is_file() {
        return Err(io::Error::from(ErrorKind::InvalidInput).into());
    }
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut archive = match ZipArchive::new(BufReader::new(file)) {
        Ok(archive) => archive,
        Err(ZipError::Io(why)) if why.kind() != ErrorKind::UnexpectedEof => return Err(why.into()),
        Err(why) => return Err(not_a_backup(&why)),
    };
    // Everything is read before anything is copied.
    let config = serde_json::from_slice(&json(&mut archive, SETTINGS)?);
    let config = config.map_err(|why| not_a_backup(&why))?;
    let document = serde_json::from_slice(&json(&mut archive, PLAYLISTS)?);
    let document: Document = document.map_err(|why| not_a_backup(&why))?;
    if document.version > VERSION {
        bail!(fl!("backup-newer"));
    }
    let unpacked = archive.decompressed_size();
    if unpacked.is_none_or(|unpacked| unpacked > u128::from(size) * MAX_RATIO) {
        return Err(not_a_backup(&"it is far larger than its file"));
    }

    let old_dir = PathBuf::from(document.music_dir);
    let renamed: Vec<(PathBuf, String)> = document
        .renamed
        .into_iter()
        .map(|(path, name)| (path.into(), name))
        .collect();
    let mut songs = Songs {
        old_dir: &old_dir,
        music_dir,
        originals: renamed.iter().map(|(p, n)| (n.as_str(), p)).collect(),
        dirs: HashMap::new(),
        places: HashMap::new(),
        copied: 0,
        extras: 0,
        failed: 0,
        full: false,
    };
    songs.copy_all(&mut archive);

    let names: HashMap<&Path, &str> = renamed
        .iter()
        .map(|(path, name)| (path.as_path(), name.as_str()))
        .collect();
    let place = |path: PathBuf| {
        let name = match names.get(path.as_path()) {
            Some(name) => Some((*name).to_owned()),
            None => archive_name(&path, &old_dir),
        };
        if let Some(place) = name.and_then(|name| songs.places.get(&name)) {
            return place.clone();
        }
        match below(&path, &old_dir) {
            Some(way) if !path.exists() => music_dir.join(way),
            _ => path,
        }
    };
    let playlists = document.playlists.into_iter().map(|record| {
        let tracks = record.tracks.into_iter().map(PathBuf::from);
        let tracks = tracks.filter(|path| path.is_absolute()).map(place);
        let name = one_line(&record.name).unwrap_or_else(|| fl!("playlist"));
        (name, tracks.collect())
    });
    Ok(Restored {
        config,
        playlists: playlists.collect(),
        copied: songs.copied,
        extras: songs.extras,
        failed: songs.failed,
    })
}

fn not_a_backup(why: &dyn std::fmt::Display) -> anyhow::Error {
    anyhow!("{why}").context(fl!("backup-unrecognised"))
}

fn json(archive: &mut Archive, name: &str) -> anyhow::Result<Vec<u8>> {
    let file = archive.by_name(name).map_err(|why| not_a_backup(&why))?;
    let mut bytes = Vec::new();
    let read = file.take(MAX_JSON + 1).read_to_end(&mut bytes);
    read.map_err(|why| not_a_backup(&why))?;
    if bytes.len() as u64 > MAX_JSON {
        bail!(fl!("import-too-large"));
    }
    Ok(bytes)
}

/// A file below `MUSIC` in the archive.
struct Item {
    index: usize,
    name: String,
    size: u64,
}

impl Item {
    /// The way to it from the music folder.
    fn way(&self) -> &Path {
        let way = self.name.strip_prefix(MUSIC);
        Path::new(
            way.and_then(|way| way.strip_prefix('/'))
                .unwrap_or_default(),
        )
    }
}

struct Songs<'a> {
    old_dir: &'a Path,
    music_dir: &'a Path,
    /// Where renamed songs were, by their name in the archive.
    originals: HashMap<&'a str, &'a PathBuf>,
    /// Where the folders of renamed songs go, as ways from the music folder.
    dirs: HashMap<PathBuf, PathBuf>,
    /// Where the songs are now, by their name in the archive.
    places: HashMap<String, PathBuf>,
    copied: usize,
    extras: usize,
    failed: usize,
    /// There is no room for more.
    full: bool,
}

impl Songs<'_> {
    fn copy_all(&mut self, archive: &mut Archive) {
        let (mut songs, mut extras) = (Vec::new(), Vec::new());
        for index in 0..archive.len() {
            let Some(Ok(name)) = archive.name_for_index(index) else {
                continue;
            };
            let mut item = Item {
                index,
                name: name.into_owned(),
                size: 0,
            };
            let list = if library::is_music(item.way()) {
                &mut songs
            } else if is_extra(item.way()) {
                &mut extras
            } else {
                continue;
            };
            match archive.by_index_raw(index) {
                Ok(file) if file.is_file() && is_plain(item.way()) => item.size = file.size(),
                _ => {
                    self.failed += 1;
                    continue;
                }
            }
            list.push(item);
        }
        self.choose_dirs(&songs, &extras);

        for song in &songs {
            let old = match self.originals.get(song.name.as_str()) {
                Some(original) => (*original).clone(),
                None => self.old_dir.join(song.way()),
            };
            let place = if old.is_absolute() && is_here(&old, song.size) {
                old
            } else {
                let place = self.place(song);
                match self.copy(archive, song, &place) {
                    Some(created) => self.copied += usize::from(created),
                    None => continue,
                }
                place
            };
            self.places.insert(song.name.clone(), place);
        }

        // Covers and lyrics are of no use without the songs, which may be elsewhere.
        let dirs: HashSet<PathBuf> = self
            .places
            .values()
            .filter_map(|place| Some(place.parent()?.to_owned()))
            .collect();
        for extra in &extras {
            let place = self.place(extra);
            if place.parent().is_some_and(|dir| dirs.contains(dir)) {
                let created = self.copy(archive, extra, &place);
                self.extras += usize::from(created == Some(true));
            }
        }
    }

    /// The names of folders with renamed songs were not chosen by the user. If one is taken by
    /// other files, all of the folder goes to another, so that it keeps its cover.
    fn choose_dirs(&mut self, songs: &[Item], extras: &[Item]) {
        let mut contents: HashMap<&Path, Vec<&Item>> = HashMap::new();
        for item in songs.iter().chain(extras) {
            if let Some(dir) = item.way().parent() {
                contents.entry(dir).or_default().push(item);
            }
        }
        for song in songs {
            let Some(dir) = song.way().parent() else {
                continue;
            };
            // The names in the archive are UTF-8.
            let (true, Some(name)) = (
                self.originals.contains_key(song.name.as_str()),
                dir.to_str(),
            ) else {
                continue;
            };
            if name.is_empty() || self.dirs.contains_key(dir) {
                continue;
            }
            let chosen = numbered(name, |name| {
                let way = Path::new(name);
                // Nor may two folders of the backup become one.
                if way != dir && contents.contains_key(way)
                    || self.dirs.values().any(|chosen| chosen == way)
                {
                    return false;
                }
                let target = self.music_dir.join(way);
                contents[dir].iter().all(|item| {
                    let place = target.join(item.way().file_name().unwrap_or_default());
                    fs::symlink_metadata(&place).is_err() || is_here(&place, item.size)
                })
            });
            self.dirs.insert(dir.to_owned(), chosen.into());
        }
    }

    fn place(&self, item: &Item) -> PathBuf {
        let way = item.way();
        let dir = way.parent().unwrap_or(Path::new(""));
        let dir = self.dirs.get(dir).map_or(dir, PathBuf::as_path);
        self.music_dir
            .join(dir)
            .join(way.file_name().unwrap_or_default())
    }

    /// Returns whether the file is new, or `None` if it could not be copied.
    fn copy(&mut self, archive: &mut Archive, item: &Item, place: &Path) -> Option<bool> {
        use ErrorKind::{QuotaExceeded, StorageFull};
        if self.full {
            self.failed += 1;
            return None;
        }
        match unpack(archive, item, place) {
            Ok(created) => Some(created),
            Err(why) => {
                tracing::warn!(name = item.name, %why, "not copied from the backup");
                self.failed += 1;
                self.full = matches!(why.kind(), StorageFull | QuotaExceeded);
                None
            }
        }
    }
}

fn is_here(path: &Path, size: u64) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == size)
}

/// Returns false if there is such a file already.
fn unpack(archive: &mut Archive, item: &Item, place: &Path) -> io::Result<bool> {
    let mut packed = archive.by_index(item.index).map_err(io::Error::from)?;
    if let Some(dir) = place.parent() {
        fs::create_dir_all(dir)?;
    }
    files::create_with(place, |file| {
        // The end is only reached, and the checksum compared, by reading on after it.
        let written = io::copy(&mut (&mut packed).take(item.size.saturating_add(1)), file)?;
        if written == item.size {
            Ok(())
        } else {
            Err(ErrorKind::InvalidData.into())
        }
    })
}
