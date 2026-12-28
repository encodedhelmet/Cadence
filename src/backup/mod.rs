// SPDX-License-Identifier: GPL-3.0-only

//! Saving the settings, playlists and music in a ZIP file, and bringing them back.

mod read;
mod write;

use crate::config::Config;
use crate::export::{file_name, is_cancelled};
use crate::files::StoredPath;
use crate::model::{Playlist, Track, TrackId};
use crate::{fl, lyrics, metadata};
use anyhow::Context;
use cosmic::dialog::file_chooser::{self, FileFilter};
use gstreamer::glib;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

const VERSION: u32 = 1;

// Names in the archive. They are the same in every language, so that any Cadence finds them.
const SETTINGS: &str = "settings.json";
const PLAYLISTS: &str = "playlists.json";
const PLAYLIST_FILES: &str = "Playlists";
const MUSIC: &str = "Music";
/// Below `MUSIC`, for songs that are not in the music folder.
const ELSEWHERE: &str = "Other folders";

/// What goes into a backup.
#[derive(Debug)]
pub struct Contents {
    pub config: Config,
    pub playlists: Vec<Playlist>,
    pub library: HashMap<TrackId, Arc<Track>>,
    pub music_dir: PathBuf,
    pub include_music: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    /// Name of the file, without its directory.
    pub file: String,
    /// Songs and what belongs to them that are missing or unreadable.
    pub skipped: usize,
}

/// What was in a backup. The files have been copied already.
#[derive(Debug, Clone, PartialEq)]
pub struct Restored {
    pub config: Config,
    /// Names and tracks. The paths are those on this computer.
    pub playlists: Vec<(String, Vec<PathBuf>)>,
    pub copied: usize,
    /// Covers and lyrics that were copied.
    pub extras: usize,
    /// Files that could not be copied. Those that were here already are not among them.
    pub failed: usize,
}

/// The content of `PLAYLISTS`.
#[derive(Serialize, Deserialize)]
struct Document {
    version: u32,
    music_dir: StoredPath,
    playlists: Vec<Record>,
    /// Songs whose name in the archive does not follow from their path, and that name.
    renamed: Vec<(StoredPath, String)>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    name: String,
    tracks: Vec<StoredPath>,
}

/// Asks where to save a backup, and saves it. Returns `None` if the user cancelled.
pub async fn export(contents: Contents) -> anyhow::Result<Option<Exported>> {
    let date = glib::DateTime::now_local().and_then(|now| now.format("%Y-%m-%d"));
    let date = date.map(String::from).unwrap_or_default();
    let name = fl!("backup-file", date = date);
    let dialog = file_chooser::save::Dialog::new()
        .title(fl!("backup-export"))
        .accept_label(fl!("save"))
        .file_name(format!("{}.zip", name.trim()))
        .filter(filter());
    let response = match dialog.save_file().await {
        Ok(response) => response,
        Err(why) if is_cancelled(&why) => return Ok(None),
        Err(why) => return Err(why).context(fl!("no-file-dialog")),
    };
    let path = response
        .url()
        .and_then(|url| url.to_file_path().ok())
        .context("the portal returned no local file")?;
    let file = file_name(&path);
    let skipped = tokio::task::spawn_blocking(move || write::save(&path, &contents)).await??;
    Ok(Some(Exported { file, skipped }))
}

/// Asks for a backup, and copies its songs to `music_dir`. Returns `None` if the user cancelled.
pub async fn import(music_dir: PathBuf) -> anyhow::Result<Option<Restored>> {
    let dialog = file_chooser::open::Dialog::new()
        .title(fl!("backup-import"))
        .accept_label(fl!("import"))
        .filter(filter())
        .filter(FileFilter::new(&fl!("all-files")).glob("*"));
    let response = match dialog.open_file().await {
        Ok(response) => response,
        Err(why) if is_cancelled(&why) => return Ok(None),
        Err(why) => return Err(why).context(fl!("no-file-dialog")),
    };
    let path = response.url().to_file_path().ok();
    let path = path.context("the portal returned something that is no local file")?;
    let restored = tokio::task::spawn_blocking(move || read::restore(&path, &music_dir)).await??;
    Ok(Some(restored))
}

fn filter() -> FileFilter {
    FileFilter::new(&fl!("backup-files"))
        .glob("*.zip")
        .glob("*.ZIP")
}

/// The name in the archive of a file in the music folder. `None` if it is elsewhere, or if its name
/// is not UTF-8.
fn archive_name(path: &Path, music_dir: &Path) -> Option<String> {
    let mut name = String::from(MUSIC);
    for part in below(path, music_dir)?.components() {
        name.push('/');
        name.push_str(part.as_os_str().to_str()?);
    }
    Some(name)
}

/// Whether a file belongs to the songs beside it: their cover, or lyrics.
fn is_extra(path: &Path) -> bool {
    let extension = path.extension();
    metadata::folder_art_rank(path).is_some()
        || extension.is_some_and(|e| lyrics::EXTENSIONS.iter().any(|known| e == *known))
}

/// The way from a directory to something in it.
fn below<'a>(path: &'a Path, dir: &Path) -> Option<&'a Path> {
    let way = path.strip_prefix(dir).ok()?;
    is_plain(way).then_some(way)
}

/// The path, or else the first with a number that is accepted.
fn numbered(path: &str, mut accept: impl FnMut(&str) -> bool) -> String {
    std::iter::once(path.to_owned())
        .chain((2u32..).map(|n| format!("{path} ({n})")))
        .find(|path| accept(path))
        .unwrap_or_else(|| path.to_owned())
}

/// Whether a relative path leads to something below where it starts.
fn is_plain(way: &Path) -> bool {
    let mut parts = way.components().peekable();
    parts.peek().is_some() && parts.all(|part| matches!(part, Component::Normal(_)))
}

#[cfg(test)]
mod tests;
