// SPDX-License-Identifier: GPL-3.0-only

//! Writing a backup.

use super::{
    Contents, Document, ELSEWHERE, MUSIC, PLAYLIST_FILES, PLAYLISTS, Record, SETTINGS, VERSION,
    archive_name, numbered,
};
use crate::export::{self, Format};
use crate::{files, library, lyrics, metadata};
use gstreamer::glib;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

/// From this size on, a file needs an entry of the newer kind. Below the real limit of 4 GiB.
const LARGE: u64 = 0xF000_0000;

type Archive<'a> = ZipWriter<BufWriter<&'a mut File>>;

/// Writes a backup, and returns how many files had to be left out.
pub fn save(path: &Path, contents: &Contents) -> anyhow::Result<usize> {
    let mut outcome = None;
    let replaced = files::replace_with(path, |file| {
        let written = write(file, contents);
        let result = written.as_ref().map(|_| ()).map_err(|_| ErrorKind::Other);
        outcome = Some(written);
        result.map_err(io::Error::from)
    });
    match (replaced, outcome) {
        (Ok(()), Some(written)) | (Err(_), Some(written @ Err(_))) => written,
        // The directory may be off limits even though the file is not.
        _ => {
            let mut file = File::create(path)?;
            let written = write(&mut file, contents);
            if written.is_err() {
                _ = file.set_len(0);
            }
            written
        }
    }
}

fn write(file: &mut File, contents: &Contents) -> anyhow::Result<usize> {
    let mut zip = ZipWriter::new(BufWriter::new(&mut *file));
    let mut songs = if contents.include_music {
        songs(contents)
    } else {
        Vec::new()
    };
    let all = songs.len();
    let mut failure = None;
    songs.retain(|(path, name)| {
        failure.is_none()
            && add_file(&mut zip, path, name).unwrap_or_else(|why| {
                failure = Some(why);
                false
            })
    });
    if let Some(why) = failure {
        return Err(why);
    }
    let mut skipped = all - songs.len();
    for (path, name) in extras(&songs) {
        skipped += usize::from(!add_file(&mut zip, &path, &name)?);
    }

    let renamed = songs
        .iter()
        .filter(|(path, name)| {
            archive_name(path, &contents.music_dir).as_deref() != Some(name.as_str())
        })
        .map(|(path, name)| (path.as_path().into(), name.clone()))
        .collect();
    let playlists = contents.playlists.iter().map(|playlist| Record {
        name: playlist.name.clone(),
        tracks: playlist.tracks.iter().map(|t| t.as_path().into()).collect(),
    });
    let document = Document {
        version: VERSION,
        music_dir: contents.music_dir.as_path().into(),
        playlists: playlists.collect(),
        renamed,
    };
    add_text(
        &mut zip,
        SETTINGS,
        &serde_json::to_vec_pretty(&contents.config)?,
    )?;
    add_text(&mut zip, PLAYLISTS, &serde_json::to_vec_pretty(&document)?)?;
    add_playlist_files(&mut zip, contents, &songs.into_iter().collect())?;

    zip.finish()?.flush()?;
    Ok(skipped)
}

/// The songs, and their names in the archive.
fn songs(contents: &Contents) -> Vec<(PathBuf, String)> {
    let listed = contents.playlists.iter().flat_map(|p| &p.tracks);
    let listed = listed
        .map(PathBuf::as_path)
        .filter(|path| library::is_music(path));
    let paths: BTreeSet<&Path> = contents.library.keys().map(AsRef::as_ref).collect();
    let paths: BTreeSet<&Path> = paths.into_iter().chain(listed).collect();

    let mut songs = Vec::with_capacity(paths.len());
    let mut elsewhere = Vec::new();
    for path in paths {
        match archive_name(path, &contents.music_dir) {
            Some(name) => songs.push((path.to_owned(), name)),
            None => elsewhere.push(path),
        }
    }
    // Each folder stays together, as its songs may share a cover.
    let mut taken: HashSet<PathBuf> = songs
        .iter()
        .filter_map(|(_, name)| Some(Path::new(name).parent()?.to_owned()))
        .collect();
    let mut dirs: HashMap<&Path, String> = HashMap::new();
    let mut names = HashSet::new();
    for path in elsewhere {
        let Some(parent) = path.parent() else {
            continue;
        };
        let dir = dirs.entry(parent).or_insert_with(|| {
            let name = export::file_name(parent);
            // A dot at the start would hide the folder from the scan.
            let name = match name.trim_start_matches('.') {
                "" => MUSIC,
                name => name,
            };
            let dir = format!("{MUSIC}/{ELSEWHERE}/{name}");
            numbered(&dir, |dir| taken.insert(dir.into()))
        });
        // Different names may be the same without what is not UTF-8.
        let file = export::file_name(path);
        let name = std::iter::once(format!("{dir}/{file}"))
            .chain((2u64..).map(|n| format!("{dir}/{n} {file}")))
            .find(|name| names.insert(name.clone()));
        songs.extend(name.map(|name| (path.to_owned(), name)));
    }
    songs
}

/// The covers and lyrics beside these songs, and their names in the archive.
fn extras(songs: &[(PathBuf, String)]) -> BTreeMap<PathBuf, String> {
    let mut extras = BTreeMap::new();
    let mut dirs = HashSet::new();
    for (path, name) in songs {
        let name = Path::new(name);
        let (Some(dir), Some(archive_dir)) = (path.parent(), name.parent()) else {
            continue;
        };
        for extension in lyrics::EXTENSIONS {
            let lyrics = path.with_extension(extension);
            if lyrics.is_file() {
                extras.insert(lyrics, name.with_extension(extension));
            }
        }
        if dirs.insert((dir, archive_dir)) {
            for art in metadata::folder_art_files(dir) {
                let name = archive_dir.join(art.file_name().unwrap_or_default());
                extras.insert(art, name);
            }
        }
    }
    // Two songs that only differ in what is not UTF-8 may claim the same name.
    let mut taken = HashSet::new();
    extras
        .into_iter()
        .map(|(path, name)| (path, name.to_string_lossy().into_owned()))
        .filter(|(_, name)| taken.insert(name.clone()))
        .collect()
}

/// Returns false if the file cannot be read. The error is one of writing the archive.
fn add_file(zip: &mut Archive, path: &Path, name: &str) -> anyhow::Result<bool> {
    // Opening a pipe would wait for someone to write to it.
    let opened = fs::metadata(path).and_then(|metadata| {
        if metadata.is_file() {
            Ok((File::open(path)?, metadata))
        } else {
            Err(ErrorKind::InvalidInput.into())
        }
    });
    let (file, metadata) = match opened {
        Ok(opened) => opened,
        Err(why) => {
            tracing::warn!(?path, %why, "left out of the backup");
            return Ok(false);
        }
    };
    let modified = metadata.modified().ok();
    let modified = modified.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    let modified = modified.and_then(|time| i64::try_from(time.as_secs()).ok());
    let modified = modified.and_then(|time| glib::DateTime::from_unix_local(time).ok());
    // Neither music nor pictures get much smaller.
    let options = options(CompressionMethod::Stored, modified);
    let options = options.large_file(metadata.len() >= LARGE);
    copy(zip, name, options, file.take(metadata.len()))
}

/// Returns false if the song cannot be read to its end, in which case none of it is kept.
fn copy(
    zip: &mut Archive,
    name: &str,
    options: SimpleFileOptions,
    mut song: impl Read,
) -> anyhow::Result<bool> {
    zip.start_file(name, options)?;
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match song.read(&mut buffer) {
            Ok(0) => return Ok(true),
            Ok(read) => zip.write_all(&buffer[..read])?,
            Err(why) if why.kind() == ErrorKind::Interrupted => (),
            Err(why) => {
                tracing::warn!(name, %why, "left out of the backup");
                zip.abort_file()?;
                return Ok(false);
            }
        }
    }
}

/// Playlists for other players. `songs` are those in the archive.
fn add_playlist_files(
    zip: &mut Archive,
    contents: &Contents,
    songs: &HashMap<PathBuf, String>,
) -> anyhow::Result<()> {
    let mut taken = HashSet::new();
    for playlist in &contents.playlists {
        let mut entries = export::entries(playlist, &contents.library);
        for entry in &mut entries {
            let name = songs.get(entry.track.id.as_ref());
            entry.relative = name.map(|name| Path::new("..").join(name));
        }
        // The number comes first, because the end of a long name is cut off.
        let file =
            std::iter::once(export::suggested_name(&playlist.name, Format::M3u8))
                .chain((2u64..).map(|n| {
                    export::suggested_name(&format!("{n} {}", playlist.name), Format::M3u8)
                }))
                // Not every file system tells the cases apart.
                .find(|file| taken.insert(file.to_lowercase()))
                .unwrap_or_default();
        let bytes = export::write(Format::M3u8, &playlist.name, &entries);
        add_text(zip, &format!("{PLAYLIST_FILES}/{file}"), &bytes)?;
    }
    Ok(())
}

fn add_text(zip: &mut Archive, name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    let now = glib::DateTime::now_local().ok();
    zip.start_file(name, options(CompressionMethod::Deflated, now))?;
    zip.write_all(bytes)?;
    Ok(())
}

fn options(method: CompressionMethod, modified: Option<glib::DateTime>) -> SimpleFileOptions {
    let options = SimpleFileOptions::default().compression_method(method);
    let modified = modified.and_then(|time| {
        DateTime::from_date_and_time(
            time.year().try_into().ok()?,
            time.month().try_into().ok()?,
            time.day_of_month().try_into().ok()?,
            time.hour().try_into().ok()?,
            time.minute().try_into().ok()?,
            time.second().try_into().ok()?,
        )
        .ok()
    });
    match modified {
        Some(modified) => options.last_modified_time(modified),
        None => options,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::repeat;
    use zip::ZipArchive;

    struct Broken;

    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("broken"))
        }
    }

    #[test]
    fn songs_that_break_off_leave_no_trace() {
        let mut file = tempfile::tempfile().unwrap();
        let mut zip = ZipWriter::new(BufWriter::new(&mut file));
        let options = options(CompressionMethod::Stored, None);
        assert!(copy(&mut zip, "a", options, &b"a"[..]).unwrap());
        // More than what follows it.
        let broken = repeat(1).take(1_000_000).chain(Broken);
        assert!(!copy(&mut zip, "b", options, broken).unwrap());
        assert!(copy(&mut zip, "c", options, &b"c"[..]).unwrap());
        let broken = repeat(1).take(1_000_000).chain(Broken);
        assert!(!copy(&mut zip, "d", options, broken).unwrap());
        zip.finish().unwrap().flush().unwrap();
        let mut zip = ZipArchive::new(file).unwrap();
        assert_eq!(zip.len(), 2);
        for name in ["a", "c"] {
            let mut text = String::new();
            zip.by_name(name)
                .unwrap()
                .read_to_string(&mut text)
                .unwrap();
            assert_eq!(text, name);
        }
    }
}
